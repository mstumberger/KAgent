//! `terminal` tool (docs/specs/tools.md section 15): find the user's terminal tabs
//! (Konsole over D-Bus, tmux panes) with the program running in each and its folder,
//! and type text into one, e.g. "tell the Claude Code session in KAgent: ...".
//! Every send asks (typing into a shell runs commands).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::exec::exec;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    /// `konsole:<service>:<path>` or `tmux:<pane>`.
    pub id: String,
    pub app: String,
    pub title: String,
    /// Foreground program (`claude`, `bash`, `vim`, ...).
    pub program: String,
    pub cwd: String,
}

impl Term {
    pub fn is_shell(&self) -> bool {
        matches!(self.program.as_str(), "bash" | "zsh" | "fish" | "sh" | "dash" | "ksh" | "tcsh" | "nu")
    }
    fn render(&self) -> String {
        format!("{}  [{}] {}  in {}  ({})", self.id, self.app, self.program, self.cwd, self.title)
    }
}

fn comm(pid: &str) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn cwd(pid: &str) -> String {
    std::fs::read_link(format!("/proc/{pid}/cwd")).map(|p| p.display().to_string()).unwrap_or_default()
}

async fn konsole_tabs(ctx: &ToolContext) -> Vec<Term> {
    let mut out = Vec::new();
    let Ok(names) = exec(ctx, &["qdbus6"]).run().await else { return out };
    for svc in names.stdout.lines().map(str::trim).filter(|l| l.starts_with("org.kde.konsole-")) {
        let Ok(paths) = exec(ctx, &["qdbus6", svc]).run().await else { continue };
        for path in paths.stdout.lines().map(str::trim).filter(|p| p.strip_prefix("/Sessions/").is_some_and(|n| n.parse::<u32>().is_ok())) {
            let q = |m: &str| {
                let m = format!("org.kde.konsole.Session.{m}");
                let (svc, path) = (svc.to_string(), path.to_string());
                async move { exec(ctx, &["qdbus6", &svc, &path, &m]).run().await.map(|r| r.stdout.trim().to_string()).unwrap_or_default() }
            };
            let fg = q("foregroundProcessId").await;
            let title = {
                let (svc, path) = (svc.to_string(), path.to_string());
                exec(ctx, &["qdbus6", &svc, &path, "org.kde.konsole.Session.title", "1"]).run().await.map(|r| r.stdout.trim().to_string()).unwrap_or_default()
            };
            out.push(Term { id: format!("konsole:{svc}:{path}"), app: "konsole".into(), title, program: comm(&fg), cwd: cwd(&fg) });
        }
    }
    out
}

/// `tmux list-panes -a -F '#{pane_id}\t#{pane_current_command}\t#{pane_current_path}\t#{session_name}:#{window_name}'`.
pub fn parse_tmux(out: &str) -> Vec<Term> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let (id, prog, path, title) = (it.next()?, it.next()?, it.next()?, it.next().unwrap_or(""));
            Some(Term { id: format!("tmux:{id}"), app: "tmux".into(), title: title.into(), program: prog.into(), cwd: path.into() })
        })
        .collect()
}

pub async fn list(ctx: &ToolContext) -> Vec<Term> {
    let mut v = konsole_tabs(ctx).await;
    if super::xdg::which("tmux").is_some() {
        if let Ok(r) = exec(ctx, &["tmux", "list-panes", "-a", "-F", "#{pane_id}\t#{pane_current_command}\t#{pane_current_path}\t#{session_name}:#{window_name}"]).run().await {
            v.extend(parse_tmux(&r.stdout));
        }
    }
    v
}

/// Target by exact id, else every word of the query must match program, folder or title
/// ("claude KAgent" -> the claude tab whose folder is .../KAgent). Ambiguity is an error.
pub fn pick<'a>(terms: &'a [Term], query: &str) -> Result<&'a Term, String> {
    if let Some(t) = terms.iter().find(|t| t.id == query) {
        return Ok(t);
    }
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Err("target required (see action list)".into());
    }
    let hay = |t: &Term| format!("{} {} {} {}", t.program, t.cwd, t.title, t.app).to_lowercase();
    let hits: Vec<&Term> = terms.iter().filter(|t| words.iter().all(|w| hay(t).contains(w.as_str()))).collect();
    match hits.len() {
        0 => Err(format!("no terminal matches '{query}'")),
        1 => Ok(hits[0]),
        n => {
            // Prefer the one whose folder name equals a query word ("KAgent" vs "KAgent-old").
            let exact: Vec<&&Term> = hits.iter().filter(|t| words.iter().any(|w| t.cwd.to_lowercase().rsplit('/').next() == Some(w.as_str()))).collect();
            if exact.len() == 1 {
                return Ok(exact[0]);
            }
            Err(format!("{n} terminals match '{query}': {}", hits.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ")))
        }
    }
}

/// The refusal of text that, typed into a shell, would write a worklog or make desktop input (the shell tool's rules), or none.
pub fn typed_refusal(text: &str) -> Option<&'static str> {
    crate::safety::worklog::shell_writes_worklog(text).or_else(|| crate::safety::desk_input::shell_sends_input(text))
}

/// A command line that runs something as root (sudo/pkexec/su/doas), anywhere in it.
pub fn is_sudo(text: &str) -> bool {
    text.split([';', '|', '&', '\n', '(', '`', '$'])
        .filter_map(|part| part.split_whitespace().next())
        .any(|w| matches!(w, "sudo" | "pkexec" | "su" | "doas" | "run0"))
}

pub struct Terminal {
    contract: ToolContract,
    /// The desktop of the xdotool way (a fake in tests): KAgent's own window is never typed into (time-tracker.md section 13.7.1).
    desk: std::sync::Arc<dyn crate::platform::own_window::Desk>,
    /// The tab the target resolved to (found by `prime`), named in the question.
    pub(super) named: super::named_target::Named,
}

impl Terminal {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "terminal",
                "The user's terminal tabs (Konsole, tmux). list: every tab with the program running in it (claude, bash, vim...) and its folder. send: type text into one tab and press Enter (enter=false to leave it unsent; empty text + enter=true only presses Enter, use that instead of re-sending); target = id from list, or words matching program/folder/title, e.g. \"claude KAgent\" for the Claude Code session in the KAgent folder. Asks first.",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["list","send"]},
                    "target":{"type":"string"},
                    "text":{"type":"string"},
                    "enter":{"type":"boolean"}
                }}),
            )
            .mutating(SideEffect::System, Risk::Medium),
            desk: std::sync::Arc::new(crate::platform::own_window::RealDesk),
            named: Default::default(),
        }
    }

    pub fn with_desk(desk: std::sync::Arc<dyn crate::platform::own_window::Desk>) -> Self {
        Self { desk, ..Self::new() }
    }
}

impl Default for Terminal {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Terminal {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    /// The tab the words point at, before the owner is asked: the question names it.
    async fn prime(&self, input: &Value) {
        self.named.clear();
        if input.get("action").and_then(Value::as_str) != Some("send") {
            return;
        }
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(10), 64_000);
        let terms = list(&ctx).await;
        match pick(&terms, input.get("target").and_then(Value::as_str).unwrap_or("")) {
            Ok(t) => {
                super::typed::resolve(input.get("target").and_then(Value::as_str).unwrap_or(""), &t.id);
                self.named.set(input, super::named_target::term(t));
            }
            Err(e) => self.named.set(input, format!("no tab yet: {e}")),
        }
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("");
        if action == "list" {
            return CallAssessment::from_contract(&self.contract, "list terminals".into(), "terminal list".into()).as_read_only();
        }
        let target = input.get("target").and_then(Value::as_str).unwrap_or("");
        let text = input.get("text").and_then(Value::as_str).unwrap_or("");
        let mut a = CallAssessment::from_contract(&self.contract, format!("type into terminal '{target}'{}: {}", self.named.get(input).map(|n| format!(" ({n})")).unwrap_or_default(), crate::util::truncate_str(text, 120)), format!("terminal send {target}"));
        // Each message is different: never covered by a remembered rule.
        a.always_ask = true;
        // Typing a destructive command into a terminal is the same as running it, and so is typing an install or a search of the whole disk: a card in every mode, as in the shell (security review 1 of #309), on
        // what Enter runs, the pieces sent before it without Enter too (review 2). The terminal's folder is not known here.
        super::typed::check(&mut a, &super::typed::key("terminal", target), text, input.get("enter").and_then(Value::as_bool).unwrap_or(true));
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("");
        // Text typed into a terminal runs as a command: a worklog write (time-tracker.md section 13.2.2) and an input program (section
        // 13.7.1) are refused as in the shell tool, before a terminal is even looked up.
        if action == "send" {
            let text = input.get("text").and_then(Value::as_str).unwrap_or("");
            if let Some(why) = typed_refusal(text) {
                return Ok(ToolOutput::error(why));
            }
            let target = input.get("target").and_then(Value::as_str).unwrap_or("");
            if let Some(why) = super::typed::refusal(&super::typed::key("terminal", target), text, input.get("enter").and_then(Value::as_bool).unwrap_or(true)) {
                return Ok(ToolOutput::error(why));
            }
            super::typed::sent(&super::typed::key("terminal", target), text, input.get("enter").and_then(Value::as_bool).unwrap_or(true));
        }
        let terms = list(&ctx).await;
        if action == "list" {
            return Ok(if terms.is_empty() { ToolOutput::ok("no Konsole tabs or tmux panes found (other terminals: use input with windows activate)") } else { ToolOutput::ok(terms.iter().map(Term::render).collect::<Vec<_>>().join("\n")) });
        }
        if action != "send" {
            return Ok(ToolOutput::error("action must be list or send"));
        }
        let text = input.get("text").and_then(Value::as_str).unwrap_or("");
        let enter = input.get("enter").and_then(Value::as_bool).unwrap_or(true);
        // Empty text + enter = just press Enter (submit what is already typed); never
        // re-send the whole text to "press Enter again".
        if (text.is_empty() && !enter) || text.len() > 8_000 {
            return Ok(ToolOutput::error("text required (max 8000 bytes), or empty text with enter=true to only press Enter"));
        }
        let t = match pick(&terms, input.get("target").and_then(Value::as_str).unwrap_or("")) {
            Ok(t) => t.clone(),
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        if t.is_shell() && is_sudo(text) {
            return Ok(ToolOutput::error("KAgent does not type sudo commands into a shell. Put the command on the clipboard (clipboard set) and let the owner paste and run it."));
        }
        let ok = if let Some(rest) = t.id.strip_prefix("konsole:") {
            let (svc, path) = rest.split_once(':').unwrap_or((rest, "/Sessions/1"));
            let first = exec(&ctx, &["qdbus6", svc, path, "org.kde.konsole.Session.sendText", if text.is_empty() { "\r" } else { text }]).run().await?;
            if !first.success() {
                if first.render().contains("Security sensitive DBus API is disabled") {
                    // Fallback: focus that Konsole window and type with xdotool (never into KAgent's own window).
                    let pid = svc.trim_start_matches("org.kde.konsole-");
                    if let Some(out) = super::terminal_x11::type_into_konsole(self.desk.as_ref(), &ctx, pid, text, enter, &t.cwd).await? {
                        return Ok(out);
                    }
                    return Ok(ToolOutput::error(
                        "Konsole blocks typing over D-Bus. The owner enables it once: Konsole -> Settings -> Configure Konsole -> General -> 'Enable the security sensitive parts of the DBus API' (then restart Konsole). Alternative: install xdotool, then KAgent types into the focused Konsole window.",
                    ));
                }
                return Ok(ToolOutput::error(format!("could not send to {}: {}", t.id, first.render())));
            }
            let mut ok = true;
            if enter && !text.is_empty() {
                // A separate carriage return: TUIs (Claude Code) treat a pasted "\n" as a newline in the prompt.
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                ok = exec(&ctx, &["qdbus6", svc, path, "org.kde.konsole.Session.sendText", "\r"]).run().await?.success();
            }
            ok
        } else if let Some(pane) = t.id.strip_prefix("tmux:") {
            let mut ok = exec(&ctx, &["tmux", "send-keys", "-t", pane, "-l", "--", text]).run().await?.success();
            if ok && enter {
                ok = exec(&ctx, &["tmux", "send-keys", "-t", pane, "Enter"]).run().await?.success();
            }
            ok
        } else {
            false
        };
        Ok(if ok {
            ToolOutput::ok(format!("sent to {} ({} in {}){}", t.id, t.program, t.cwd, if enter { " and pressed Enter" } else { "" }))
        } else {
            ToolOutput::error(format!("could not send to {}", t.id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, prog: &str, cwd: &str) -> Term {
        Term { id: id.into(), app: "konsole".into(), title: format!("{} : {prog}", cwd.rsplit('/').next().unwrap_or("")), program: prog.into(), cwd: cwd.into() }
    }

    #[test]
    fn picks_the_right_tab() {
        let terms = vec![t("konsole:a:/Sessions/1", "claude", "/home/u/SI/KAgent"), t("konsole:b:/Sessions/1", "bash", "/home/u"), t("konsole:c:/Sessions/1", "claude", "/home/u/SI/ReelGen")];
        assert_eq!(pick(&terms, "claude KAgent").unwrap().id, "konsole:a:/Sessions/1");
        assert_eq!(pick(&terms, "reelgen").unwrap().id, "konsole:c:/Sessions/1");
        assert!(pick(&terms, "claude").unwrap_err().contains("2 terminals match"));
        assert_eq!(pick(&terms, "konsole:b:/Sessions/1").unwrap().program, "bash");
        assert!(pick(&terms, "vim").is_err());
        assert!(terms[1].is_shell() && !terms[0].is_shell());
        assert!(is_sudo("sudo apt install x") && is_sudo("cd /tmp && sudo rm -rf x") && is_sudo("echo hi | sudo tee /etc/x") && is_sudo("pkexec bash"));
        assert!(!is_sudo("echo sudo is fine as an argument") && !is_sudo("ls -la"));
    }

    #[test]
    fn tmux_and_assessment() {
        let p = parse_tmux("%1\tclaude\t/home/u/KAgent\twork:0\n%2\tzsh\t/tmp\twork:1\n");
        assert_eq!((p[0].id.as_str(), p[0].program.as_str(), p[1].cwd.as_str()), ("tmux:%1", "claude", "/tmp"));
        let tool = Terminal::new();
        assert!(tool.assess(&json!({"action": "list"})).read_only);
        let a = tool.assess(&json!({"action": "send", "target": "claude", "text": "hi"}));
        assert!(a.always_ask && !a.read_only);
    }

    /// Second security review, 3: text typed into a terminal is held to the shell tool's rules, before any terminal is looked up.
    #[tokio::test]
    async fn a_worklog_write_or_an_input_program_is_not_typed_into_a_terminal() {
        let t = Terminal::new();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 16_000);
        for (text, why) in [
            ("acli jira workitem worklog add --key KA-1 --time 1h", crate::safety::worklog::REFUSED),
            ("curl -sd @b.json https://x.atlassian.net/rest/api/3/issue/KA-1/worklog", crate::safety::worklog::REFUSED),
            ("xdotool key Return", crate::safety::desk_input::REFUSED),
        ] {
            let out = t.call(json!({"action": "send", "target": "nowhere", "text": text}), ctx.clone()).await.unwrap();
            assert!(out.is_error && out.content == why, "{text}: {}", out.content);
        }
    }
}
