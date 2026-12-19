//! The shell tool (tools.md section 5): read-only detection over an allowlist,
//! everything else is mutating and asks for approval.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::background::Background;
use super::exec::exec;
use super::parse;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

/// Programs whose every invocation is read-only.
const SIMPLE_RO: &[&str] = &[
    "ls", "cat", "head", "tail", "grep", "egrep", "rg", "wc", "stat", "file", "df", "du", "free",
    "uptime", "uname", "ps", "pgrep", "lsblk", "lscpu", "lspci", "lsusb", "lsmod", "ip", "ss",
    "hostnamectl", "timedatectl", "localectl", "dmesg", "journalctl", "sensors", "nvidia-smi",
    "which", "id", "whoami", "date", "env", "printenv", "sort", "uniq", "cut", "awk", "apt-cache",
];

/// Programs read-only only with a constrained subcommand: allowed first-argument
/// prefixes. `None` entries use special checks in `constrained_ok`.
const CONSTRAINED: &[(&str, &[&str])] = &[
    ("systemctl", &["status", "show", "cat", "list-", "is-"]),
    ("apt", &["list", "show", "policy"]),
    ("dpkg", &["-l", "-L", "-S", "-s"]),
    ("rpm", &["-q"]),
    ("dnf", &["list", "info", "search", "repoquery", "check-update", "history list", "history info", "updateinfo"]),
    ("pacman", &["-Q", "-Si", "-Ss"]),
    ("snap", &["list", "info"]),
    ("flatpak", &["list", "info"]),
    ("docker", &["ps", "images", "inspect", "logs"]),
    ("podman", &["ps", "images", "inspect", "logs"]),
    ("wpctl", &["status", "inspect"]),
    ("nmcli", &["general", "dev status", "dev wifi list", "con show"]),
    ("bluetoothctl", &["devices", "info", "show"]),
];

fn constrained_ok(prog: &str, words: &[&str]) -> bool {
    let sub = words.get(1).copied().unwrap_or("");
    match prog {
        "sed" => !words.iter().skip(1).any(|w| *w == "-i" || w.starts_with("--in-place")),
        "find" => !words.iter().skip(1).any(|w| ["-delete", "-exec", "-ok", "-fprint"].contains(w)),
        _ => {
            let Some(allowed) = CONSTRAINED.iter().find(|(p, _)| *p == prog).map(|(_, a)| a) else {
                return false;
            };
            // nmcli needs two-word checks (dev status, dev wifi list, con show).
            if prog == "nmcli" {
                let two = if sub == "dev" || sub == "con" {
                    format!("{sub} {}", words.get(2).copied().unwrap_or(""))
                } else {
                    sub.to_string()
                };
                if allowed.iter().any(|p| two == *p) {
                    return true;
                }
                return sub == "dev"
                    && words.get(2) == Some(&"wifi")
                    && words.get(3).is_some_and(|w| w.starts_with("list"));
            }
            allowed.iter().any(|p| sub.starts_with(p))
        }
    }
}

/// Is this command line read-only per the allowlist (tools.md section 5)?
pub fn assess_read_only(command: &str) -> bool {
    if command.contains('\n') || command.chars().any(|c| ">`<".contains(c) || c == ';' || c == '&') {
        return false;
    }
    if command.contains("$(") {
        return false;
    }
    command.split('|').all(|segment| {
        let words: Vec<&str> = segment.split_whitespace().collect();
        let Some(prog) = words.first() else { return false };
        if SIMPLE_RO.contains(prog) {
            return true;
        }
        if prog == &"sed" || prog == &"find" || CONSTRAINED.iter().any(|(p, _)| p == prog) {
            return constrained_ok(prog, &words);
        }
        false
    })
}

pub struct Shell {
    contract: ToolContract,
    /// The background tasks `background: true` starts (agents.md section 4).
    tasks: Background,
}

impl Shell {
    pub fn new() -> Self {
        Self::with_tasks(Background::shared())
    }

    /// With a registry of background tasks of the caller's (the daemon's, or a test's).
    pub fn with_tasks(tasks: Background) -> Self {
        Self {
            contract: ToolContract::read_only(
                "shell",
                "Run a bash command line. Read-only commands (ls, cat, grep, ip, journalctl -k, systemctl status, ...) and the commands the owner put on his allow list run without approval; anything else asks. Prefer the typed tools (sysctl, systemd, files) when one fits. A command runs at most timeout_ms (default 30 s, at most 120 s). background: true starts it and answers at once with a task id (read its output with task_output, stop it with task_stop); to wait for it call task_output with wait_sec, not sleep. A program that does not exit (a window, a server) is killed at the time limit in the foreground: start it with background: true to leave it running.",
                json!({"type":"object","required":["command"],"properties":{
                    "command":{"type":"string","description":"bash command line"},
                    "cwd":{"type":"string"},
                    "sudo":{"type":"boolean","description":"run as root through the root helper, when the owner switched the root shell on (asks every time, never remembered)"},
                    "background":{"type":"boolean","description":"true: run it in the background; the answer is {taskId, outputFile} at once"},
                    "timeout_ms":{"type":"integer","description":"how long the command may run, in milliseconds: default 30000, at most 120000; longer work goes in the background"}
                }}),
            )
            .mutating(SideEffect::System, Risk::Medium)
            .timeout(30_000, 120_000),
            tasks,
        }
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct ShellArgs {
    command: Option<String>,
    cwd: Option<String>,
    sudo: Option<bool>,
    background: Option<bool>,
}

#[async_trait]
impl Tool for Shell {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        let cwd = input.get("cwd").and_then(Value::as_str);
        let sudo = input.get("sudo").and_then(Value::as_bool).unwrap_or(false);
        let words: Vec<&str> = command.split_whitespace().collect();
        let rule_key = words
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let mut a = if assess_read_only(command) {
            CallAssessment::from_contract(&self.contract, truncate(command, 100), rule_key).as_read_only()
        } else {
            CallAssessment::from_contract(&self.contract, truncate(command, 100), rule_key)
        };
        // Destructive, it changes KAgent's own configuration (hooks.md section 5), reads one of its
        // credentials or calls its own API (token-guard.md): all ask in every mode.
        if crate::safety::looks_destructive(command)
            || crate::agent::hooks::protect::protected_command(command, cwd)
            || crate::agent::hooks::protect::credential_command(command, cwd)
            || crate::agent::hooks::protect::own_api(command)
        {
            a = a.destructive();
        }
        // The `sudo` option: a root action through the helper's `shell_root` (priv-ops.md section 7). The card shows the
        // exact command; by voice it is said in words, or it is a card when it cannot be said faithfully.
        if sudo {
            a.summary = format!("as ROOT: {}", truncate(command, 300));
            a.rule_key = "shell sudo".into();
            a.root_action = true;
            a.unsayable = !sayable(command);
            a.kagent_says = true;
            // Refused in `precheck` and in `call`; the summary says why in case a card is drawn at all.
            if crate::safety::hidden_reason(command).is_some() {
                a.summary = "as ROOT: a command with hidden characters (refused)".into();
                a.unsayable = true;
            }
            a.timeout_ms = Some(130_000);
            a.ask_reason = Some(match crate::safety::destructive_reason(command) {
                Some(why) => format!("runs as ROOT and looks destructive: {why}"),
                None => "runs as ROOT: check the exact command".into(),
            });
        }
        // Root in the command text (`sudo x`, `doas x`, `su -c x`) is assessed as `sudo: true`: it asks in every mode.
        let text_root = crate::safety::runs_as_root(command);
        if sudo || text_root {
            if text_root && !sudo {
                a.ask_reason = Some("the command runs a program as root (sudo): needs your confirmation".into());
            }
            a.privileged = true;
            a.always_ask = true;
            a.read_only = false;
            a.risk = Risk::High;
        }
        // An install, or a search of the whole disk, asks in every mode, `full` included, before any allow-list entry or remembered
        // rule (tools.md section 5, #309). A root line already asks every time with its own reason.
        if !a.privileged {
            if let Some(why) = crate::platform::installs::install_reason(command).or_else(|| crate::safety::wide_search::reason(command)) {
                a.full_asks = true;
                a.read_only = false;
                a.needs_approval = true;
                a.ask_reason = Some(why);
            }
        }
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: ShellArgs = parse(input)?;
        let Some(command) = args.command.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Ok(ToolOutput::error("command is required"));
        };
        // A worklog write is the owner's own (time-tracker.md section 13.2.2): refused here too, whatever the card said.
        if let Some(why) = crate::safety::worklog::shell_writes_worklog(command) {
            return Ok(ToolOutput::error(why));
        }
        // A click or a key on the desktop goes through `input`, which checks where it lands (time-tracker.md section 13.7.1).
        if let Some(why) = crate::safety::desk_input::shell_sends_input(command) {
            return Ok(ToolOutput::error(why));
        }
        // A worker of a sandboxed project (workflows.md section 29.4): the command runs in the check sandbox, never as the owner.
        if let Some(wbox) = crate::sandbox::worker::WorkerBox::current().filter(|b| b.sandboxed()) {
            return Ok(wbox.shell(command, args.sudo == Some(true), args.background == Some(true), args.cwd.clone().map(expand_tilde), &ctx).await);
        }
        if args.sudo == Some(true) {
            if args.background == Some(true) {
                return Ok(ToolOutput::error("not executed: a root command does not run in the background; call it without background"));
            }
            if let Some(why) = crate::safety::hidden_reason(command) {
                return Ok(ToolOutput::error(format!("not executed: {why}")));
            }
            // As ONE string to the helper, which runs it with its own limits; the daemon adds nothing.
            let out = super::privop::apply_root(&ctx, "shell", &format!("root shell: {}", truncate(command, 200)), json!({"op": "shell_root", "command": command})).await?;
            if out.is_error && out.content.contains("root shell disabled") {
                return Ok(ToolOutput::error(super::privinfo::root_shell_refusal("the root shell is off (the owner switched it off in the meantime)")));
            }
            return Ok(out);
        }
        // A command the owner's allow list allowed (allow-list.md section 1.2): its entry's absolute program with the
        // parsed arguments, no shell and no PATH lookup, so what was matched is what runs.
        if let Some(run) = crate::allowlist::ListedRun::current(command).filter(|_| args.background != Some(true)) {
            let r = exec(&ctx, &run.argv).cwd(args.cwd.clone().map(expand_tilde)).run().await?;
            let out = r.render();
            return Ok(if r.success() { ToolOutput::ok(out) } else { ToolOutput::error(out) });
        }
        // In the background (agents.md section 4): started in its own process group, the
        // answer comes at once. What the call may do is judged as always (`assess`).
        if args.background == Some(true) {
            return Ok(match self.tasks.start(&ctx.session_id, command, args.cwd.clone().map(expand_tilde)).await {
                Ok(info) => ToolOutput::json(&json!({"taskId": info.id, "outputFile": info.output_file})),
                Err(reason) => ToolOutput::error(reason),
            });
        }
        let r = exec(&ctx, &["bash".to_string(), "-c".into(), command.to_string()])
            .cwd(args.cwd.clone().map(expand_tilde))
            .run()
            .await?;
        // A window or a server does not exit: the answer names the way to leave it running (tools.md section 5, #309).
        let mut out = super::shell_hint::with_hint(command, &r, r.render());
        if let Some(note) = failure_note(command, r.success()) {
            out.push('\n');
            out.push_str(note);
        }
        Ok(if r.success() { ToolOutput::ok(out) } else { ToolOutput::error(out) })
    }
    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        // No card for a worklog write: it is the owner's own (time-tracker.md section 13.2.2).
        if let Some(why) = input.get("command").and_then(Value::as_str).and_then(crate::safety::worklog::shell_writes_worklog) {
            return Some(why.to_string());
        }
        if let Some(why) = input.get("command").and_then(Value::as_str).and_then(crate::safety::desk_input::shell_sends_input) {
            return Some(why.to_string());
        }
        if input.get("sudo").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        // No card for a command whose text is not what it shows (security review F3).
        if let Some(why) = input.get("command").and_then(Value::as_str).and_then(crate::safety::hidden_reason) {
            return Some(format!("not executed: {why}"));
        }
        // No card for a dead end (priv-ops.md section 7): the helper says whether the owner switched the root shell on.
        match super::privinfo::helper_state(ctx).await {
            s if s.older() => Some(super::privinfo::root_shell_refusal("the installed root helper is older than this KAgent and has no root shell switch the daemon can read: the owner reinstalls it (Settings -> General -> Root)")),
            s => match s.root_shell() {
                Some(true) => None,
                Some(false) => Some(super::privinfo::root_shell_refusal("the root shell is off")),
                None => match s {
                    super::privinfo::HelperState::Unknown(why) if why.starts_with("not asked") => None,
                    super::privinfo::HelperState::Unknown(why) => Some(super::privinfo::root_shell_refusal(&format!("the root shell cannot be used: {why}"))),
                    _ => None,
                },
            },
        }
    }
    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let command = input.get("command").and_then(Value::as_str)?;
        (input.get("sudo").and_then(Value::as_bool) == Some(true)).then(|| format!("Runs as ROOT through the root helper (bash -c, 120 s, the helper's own environment):\n{command}"))
    }
}

/// What a failed command with `sudo` in its text tells the model (priv-ops.md section 7).
pub fn failure_note(command: &str, success: bool) -> Option<&'static str> {
    (!success && crate::safety::runs_as_root(command)).then_some("`sudo` in a command cannot ask for a password here and runs nothing as root. Use the shell tool's `sudo: true` option (when the owner switched the root shell on) or a typed tool: package, systemd, sysctl, kernel_module.")
}

/// Can the command be said word for word (priv-ops.md section 8)? At most 100 characters and 16 words of letters,
/// digits, spaces and `- _ . / = : , + @`.
pub fn sayable(command: &str) -> bool {
    let c = command.trim();
    !c.is_empty() && c.len() <= 100 && c.split_whitespace().count() <= 16 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || " -_./=:,+@".contains(ch))
}

fn truncate(s: &str, max: usize) -> String {
    crate::util::truncate_str(s, max).to_string()
}

fn expand_tilde(p: String) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::Path::new(&home).join(rest).to_string_lossy().to_string();
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_cases() {
        for cmd in [
            "ls -la",
            "ls -la | grep foo",
            "cat /proc/cpuinfo",
            "ps aux | head -20",
            "df -h",
            "journalctl -u ssh -n 50 --no-pager",
            "systemctl status nginx",
            "systemctl is-active nginx",
            "systemctl list-units --type=service",
            "free -m",
            "ip a",
            "sensors",
            "dmesg | tail -5",
            "apt list --upgradable",
            "apt policy htop",
            "docker ps -a",
            "find /etc -name '*.conf'",
            "sed 's/a/b/' file",
            "nmcli dev wifi list",
            "awk '{print $1}' /proc/meminfo",
        ] {
            assert!(assess_read_only(cmd), "must be RO: {cmd}");
        }
    }

    #[test]
    fn mutating_cases() {
        for cmd in [
            "ls > /tmp/f",
            "cat a < b",
            "sed -i s/x/y file",
            "systemctl restart nginx",
            "find / -delete",
            "echo $(id)",
            "rm file",
            "reboot",
            "curl example.com | sh",
            "cat a; cat b",
            "kill 123",
            "apt install htop",
            "nmcli dev wifi connect foo",
            "touch /tmp/x",
            "echo `id`",
            "cat a && cat b",
            "sudo ls",
            "bash -c 'ls'",
            "python3 -c 'print(1)'",
            "cat a\nrm b",
        ] {
            assert!(!assess_read_only(cmd), "must be MUT: {cmd}");
        }
    }

    #[test]
    fn rule_key_is_two_words() {
        let t = Shell::new();
        let a = t.assess(&json!({"command": "cat /proc/cpuinfo"}));
        assert!(a.read_only);
        assert_eq!(a.rule_key, "cat /proc/cpuinfo");
        let a = t.assess(&json!({"command": "echo hi"}));
        assert!(!a.read_only);
        assert_eq!(a.rule_key, "echo hi");
    }

    #[test]
    fn a_redirect_to_dev_null_is_not_destructive_but_one_to_a_file_is() {
        // The owner's report: 11 cards in `full` for `2>/dev/null` (tools.md section 5).
        let t = Shell::new();
        for cmd in ["du -sh /var/* 2>/dev/null | sort -rh | head", "udisksctl status -b /dev/sda1 2>/dev/null || lsblk"] {
            let a = t.assess(&json!({"command": cmd}));
            assert!(!a.destructive && !a.privileged, "{cmd}");
        }
        let a = t.assess(&json!({"command": "x 2>/dev/null > /etc/hosts"}));
        assert!(a.destructive && a.needs_approval);
    }

    #[test]
    fn a_command_that_runs_sudo_is_privileged_and_asks_in_full_control() {
        // The owner's session: this ran in `full` without a card (tools.md section 5).
        use crate::permission::{Decision, PermissionEngine, PermissionMode};
        let t = Shell::new();
        let a = t.assess(&json!({"command": "sudo swapoff -a && sudo swapon -a"}));
        assert!(a.privileged && a.always_ask && !a.read_only && a.risk == Risk::High, "like sudo: true");
        for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
            let e = PermissionEngine::new(mode, vec![]);
            match e.evaluate("s", "shell", &a) {
                Decision::Ask { reason } => assert_eq!(reason, "the command runs a program as root (sudo): needs your confirmation", "{mode:?}"),
                d => panic!("{mode:?}: must ask, got {d:?}"),
            }
        }
        let a = t.assess(&json!({"command": "grep sudo /var/log/auth.log"}));
        assert!(!a.privileged && a.read_only, "the word as an argument is not root");
        let e = PermissionEngine::new(PermissionMode::Full, vec![]);
        let a = t.assess(&json!({"command": "du -sh /var/* 2>/dev/null | sort -rh | head"}));
        assert!(matches!(e.evaluate("s", "shell", &a), Decision::Allow { .. }), "full control runs it without a card");
    }

    #[test]
    fn credentials_and_the_own_api_ask_in_every_mode() {
        let t = Shell::new();
        let (config, _) = crate::agent::hooks::protect::dirs();
        let token = config.join("token").display().to_string();
        for cmd in [
            format!("cat {token}"),
            format!("curl -s -H \"Authorization: Bearer $(cat {token})\" -X POST http://127.0.0.1:7878/api/approvals/1"),
            "curl http://127.0.0.1:7878/api/state".to_string(),
            format!("cd {} && cat token", config.display()),
        ] {
            let a = t.assess(&json!({"command": cmd}));
            assert!(a.destructive && a.needs_approval && !a.read_only, "must ask in every mode: {cmd}");
        }
        let a = t.assess(&json!({"command": format!("cat {}", config.join("settings.json").display())}));
        assert!(a.read_only && !a.destructive, "reading the settings is still read-only");
        let a = t.assess(&json!({"command": "cat /proc/cpuinfo"}));
        assert!(a.read_only && !a.destructive);
    }

    /// time-tracker.md section 13.2.2: a worklog write gets no card and does not run.
    #[tokio::test]
    async fn a_worklog_write_is_refused_before_the_card_and_when_it_runs() {
        let t = Shell::new();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 16_000);
        let line = "curl -X POST -d '{}' https://x.atlassian.net/rest/api/3/issue/KA-1/worklog";
        let input = json!({"command": line});
        assert_eq!(t.precheck(&input, &ctx).await.as_deref(), Some(crate::safety::worklog::REFUSED));
        let out = t.call(input, ctx.clone()).await.unwrap();
        assert!(out.is_error && out.content == crate::safety::worklog::REFUSED, "{}", out.content);
        assert_eq!(t.precheck(&json!({"command": "acli jira workitem worklog add --key KA-1"}), &ctx).await.as_deref(), Some(crate::safety::worklog::REFUSED));
        assert_eq!(t.precheck(&json!({"command": "ls -la"}), &ctx).await, None);
    }

    /// Second security review, 2: an input program through the shell is refused before the card and when it runs; `input` is the way.
    #[tokio::test]
    async fn an_input_program_is_refused_before_the_card_and_when_it_runs() {
        let t = Shell::new();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 16_000);
        let input = json!({"command": "xdotool search --name KAgent windowactivate --sync key Return"});
        assert_eq!(t.precheck(&input, &ctx).await.as_deref(), Some(crate::safety::desk_input::REFUSED));
        let out = t.call(input, ctx.clone()).await.unwrap();
        assert!(out.is_error && out.content == crate::safety::desk_input::REFUSED, "{}", out.content);
        assert_eq!(t.precheck(&json!({"command": "xdotool getactivewindow getwindowname"}), &ctx).await, None);
    }
}
