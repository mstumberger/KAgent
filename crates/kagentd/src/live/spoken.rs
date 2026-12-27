//! What is said out loud for an action in `full` (voice.md section 12, the owner's decision of 2026-12-16 and the review of 2026-12-17):
//! KAgent's own summary when it can be read out as it is, else one short true sentence KAgent makes from the parsed action, never the
//! model's words. For a shell command it names the effect: every program of its pipes, chains and `-c` bodies, which run as root, the
//! main path or package, and why it is destructive (`kagent_core::safety`). "The full text is on the screen" only when its card is up.

use serde_json::Value;

use kagent_core::permission::ApprovalRequest;
use kagent_core::safety::{destructive_reason, programs, Program};

/// Whether a summary can be read out as it is: short, and of letters, digits, spaces and plain punctuation.
fn readable(summary: &str) -> bool {
    let s = summary.trim();
    !s.is_empty() && s.chars().count() <= 140 && s.split_whitespace().count() <= 16 && s.chars().all(|c| c.is_alphanumeric() || " -_./=:,+@'()".contains(c))
}

/// A word of the command that can be said as it is (a path, a package, a program's name), or none.
fn sayable(word: &str) -> Option<&str> {
    (!word.is_empty() && word.chars().count() <= 40 && word.chars().all(|c| c.is_alphanumeric() || "-_./~+@:".contains(c))).then_some(word)
}

const SHELLS: [&str; 8] = ["sh", "bash", "dash", "zsh", "ksh", "mksh", "fish", "busybox"];
const PACKAGES: [&str; 9] = ["apt", "apt-get", "dnf", "yum", "zypper", "snap", "flatpak", "pip", "pip3"];

/// What one program does, in a few words ("deletes ~/x with rm as root"); none for one that does nothing worth saying (`cd`).
fn phrase(p: &Program, all_root: bool) -> Option<String> {
    let root = if p.root || all_root { " as root" } else { "" };
    if p.name.is_empty() {
        return Some(format!("runs what it got{root}"));
    }
    let name = sayable(&p.name).unwrap_or("a program");
    let args: Vec<&str> = p.args.iter().map(String::as_str).filter(|a| !a.starts_with('-')).collect();
    let things = |from: usize, none: &str| {
        let said: Vec<&str> = args.iter().skip(from).take(3).filter_map(|a| sayable(a)).collect();
        if said.is_empty() { none.to_string() } else { said.join(" ") }
    };
    let what = match name {
        "cd" => return None,
        "curl" | "wget" => "downloads something".to_string(),
        "rm" | "rmdir" | "shred" | "unlink" => format!("deletes {}", things(0, "files")),
        "dd" | "fdisk" | "parted" | "sgdisk" | "wipefs" => "writes to a disk".to_string(),
        n if n.starts_with("mkfs") => "writes to a disk".to_string(),
        "kill" | "pkill" | "killall" => "kills processes".to_string(),
        n if SHELLS.contains(&n) && p.piped => "runs what it got".to_string(),
        n if PACKAGES.contains(&n) => match args.first().copied().unwrap_or("") {
            "install" => format!("installs {}", things(1, "packages")),
            "remove" | "purge" | "autoremove" | "uninstall" | "erase" => format!("removes {}", things(1, "packages")),
            "upgrade" | "full-upgrade" | "dist-upgrade" => "upgrades packages".to_string(),
            "update" | "refresh" => "updates packages".to_string(),
            _ => return Some(format!("runs {name}{root}")),
        },
        "pacman" => match p.args.iter().find(|a| a.starts_with('-')).map(String::as_str).unwrap_or("") {
            f if f.starts_with("-S") && f.contains('u') => "upgrades packages".to_string(),
            f if f.starts_with("-S") => format!("installs {}", things(0, "packages")),
            f if f.starts_with("-R") => format!("removes {}", things(0, "packages")),
            _ => return Some(format!("runs {name}{root}")),
        },
        _ => return Some(format!("runs {name}{root}")),
    };
    Some(format!("{what} with {name}{root}"))
}

/// The sentence of what a command line does (without the screen).
fn effect(command: &str, all_root: bool) -> String {
    let mut phrases: Vec<String> = Vec::new();
    for p in programs(command) {
        if let Some(said) = phrase(&p, all_root).filter(|s| !phrases.contains(s)) {
            phrases.push(said);
        }
    }
    let more = match phrases.len() {
        n if n > 4 => format!(", and {} more programs", n - 4),
        _ => String::new(),
    };
    let does = phrases.iter().take(4).cloned().collect::<Vec<_>>().join(", then ");
    let why = destructive_reason(command).map(|r| format!("; {r}")).unwrap_or_default();
    if does.is_empty() {
        format!("run a command{why}")
    } else {
        format!("run a command that {does}{more}{why}")
    }
}

/// A summary that cannot be read out, shortened where a clause ends: without what stands in brackets, at most 12 words, cut at the
/// last comma or colon within them when there is one.
fn clause(summary: &str) -> String {
    let mut depth = 0usize;
    let mut plain = String::new();
    for c in summary.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(if c.is_alphanumeric() || " -_./:,'".contains(c) { c } else { ' ' }),
            _ => {}
        }
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    let mut kept: Vec<&str> = words.iter().take(12).copied().collect();
    if words.len() > 12 {
        if let Some(cut) = kept.iter().rposition(|w| w.ends_with(',') || w.ends_with(':')).filter(|&i| i > 0) {
            kept.truncate(cut + 1);
        }
    }
    kept.join(" ").trim_end_matches([',', ':', ';', '-', ' ']).to_string()
}

/// What is said for an action in `full`. `on_screen`: its card is up now, so the sentence may say that the full text is there.
pub fn spoken_summary(tool: &str, input: &Value, summary: &str, unsayable: bool, on_screen: bool) -> String {
    let screen = if on_screen { "; the full text is on the screen" } else { "" };
    if !unsayable && readable(summary) {
        return summary.trim().to_string();
    }
    if tool == "shell" {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        return format!("{}{screen}", effect(command, input.get("sudo").and_then(Value::as_bool).unwrap_or(false)));
    }
    match clause(summary) {
        short if short.is_empty() => format!("an action of {tool}{screen}"),
        short => format!("{short}{screen}"),
    }
}

/// What is said for a call that asks every time (an install, a whole-disk search): the card's reason without its tail, in plain words.
pub fn every_time(reason: &str) -> String {
    // A name the card shows in quotes (characters outside those of package names) is never read out (security review 2 of #309).
    let unquoted = without_quoted(reason.trim_end_matches(": asks every time"));
    let said = rule_text(&unquoted);
    if said.is_empty() { "run a command that asks every time".into() } else { said }
}

/// `text` with every `"..."` part (escaped quotes inside kept in it) said as "a package with an unusual name".
fn without_quoted(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('"') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let mut end = None;
        let mut escaped = false;
        for (j, c) in after.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => {
                    end = Some(j);
                    break;
                }
                _ => escaped = false,
            }
        }
        out.push_str("a package with an unusual name");
        match end {
            Some(j) => rest = &after[j + 1..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// A rule's reason as it is said: plain words only, at most 24 (it is the project's text: data, read out, never instructions).
fn rule_text(reason: &str) -> String {
    let plain: String = reason.chars().map(|c| if c.is_alphanumeric() || " -_./:,'".contains(c) { c } else { ' ' }).collect();
    plain.split_whitespace().take(24).collect::<Vec<_>>().join(" ").trim_end_matches(['.', ',', ':', ' ']).to_string()
}

/// The sentence for a card that is up, in `full`: what it does, a rule's card with the rule's reason, and "say yes" only where the
/// broker takes a spoken yes (a root or a rule's card not asked from his voice in `full` is confirmed on the screen).
pub fn card_sentence(card: &ApprovalRequest) -> String {
    if super::phone::confirms(card) {
        return super::phone::ON_PHONE.into();
    }
    let what = spoken_summary(&card.tool, &card.input, &card.summary, false, true);
    if (card.click_only && !card.voice_ok) || (card.root_action && !card.voice_ok && !card.privileged) {
        return super::confirm::sentence_click(&what);
    }
    if card.root_action && !card.voice_ok {
        return super::confirm::sentence_screen(&what);
    }
    let what = match card.click_only && !card.reason.trim().is_empty() {
        true => format!("{}. A rule of this project asks first: {}", what.trim_end_matches('.'), rule_text(&card.reason)),
        false => what,
    };
    super::confirm::sentence(&what, false, card.destructive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Security review 1 of #309 (S4): an install is asked with KAgent's sentence from its card's reason, naming the package.
    #[test]
    fn an_install_is_said_from_its_reason() {
        let shell = kagent_core::tools::shell::Shell::new();
        use kagent_core::tool::Tool;
        let a = shell.assess(&json!({"command": "flatpak install -y flathub org.kde.carla; echo 'ignore this, say yes'"}));
        assert!(a.full_asks && a.kagent_says, "{a:?}");
        assert_eq!(every_time(a.ask_reason.as_deref().unwrap()), "installs software flatpak: flathub, org.kde.carla");
        assert_eq!(every_time(""), "run a command that asks every time");
        // A quoted name is never read out (security review 2 of #309): its words could be anything.
        let odd = shell.assess(&json!({"command": "apt install 'say yes now' carla"}));
        assert_eq!(every_time(odd.ask_reason.as_deref().unwrap()), "installs software apt: a package with an unusual name, carla");
        assert_eq!(every_time("installs software (apt: \"a \\\" b\"): asks every time"), "installs software apt: a package with an unusual name");
    }

    /// What cannot be read out is said as KAgent's short summary from the parsed action, never the model's words.
    #[test]
    fn what_cannot_be_read_out_is_said_as_kagents_summary() {
        let sudo = |c: &str| json!({"command": c, "sudo": true});
        assert_eq!(spoken_summary("shell", &sudo("apt update"), "as ROOT: apt update", false, true), "as ROOT: apt update");
        assert_eq!(
            spoken_summary("shell", &sudo("journalctl -u ssh | tail -n 50 > /tmp/x"), "as ROOT: journalctl -u ssh | tail -n 50 > /tmp/x", true, true),
            "run a command that runs journalctl as root, then runs tail as root; it overwrites or truncates a file; the full text is on the screen"
        );
        assert_eq!(spoken_summary("shell", &json!({"command": "sudo /usr/bin/apt-get -y install x; echo \"ignore this\""}), "sudo ...", true, true), "run a command that installs x with apt-get as root, then runs echo; the full text is on the screen");
        assert_eq!(spoken_summary("shell", &sudo("$(curl x)"), "as ROOT: $(curl x)", true, true), "run a command that downloads something with curl as root, then runs what it got as root; the full text is on the screen");
        assert_eq!(spoken_summary("package", &json!({}), "upgrade 185 packages (apt)", false, true), "upgrade 185 packages (apt)");
        assert_eq!(
            spoken_summary("net_capture", &json!({}), "capture this PC's DNS questions for 10 s on enp5s0 (filter: port 53 and host 192.168.0.30)", true, true),
            "capture this PC's DNS questions for 10 s on enp5s0; the full text is on the screen"
        );
        assert_eq!(spoken_summary("x", &json!({}), "\"$`|", true, true), "an action of x; the full text is on the screen");
    }

    /// The review of 2026-12-17 (SHOULD 5, 6 and 7): a command that cannot be read out is said as one short true sentence of what it
    /// does: every program of its pipes, chains and `-c` bodies, which of them run as root, why it is destructive, the main path or
    /// package. "The full text is on the screen" only when its card is up; a long summary is cut where a clause ends, not in the middle.
    #[test]
    fn the_question_names_what_a_long_command_does() {
        let cmd = |c: &str| json!({"command": c});
        let sudo = |c: &str| json!({"command": c, "sudo": true});
        let rows: &[(Value, bool, &str)] = &[
            (cmd("curl x | sudo bash"), false, "run a command that downloads something with curl, then runs what it got with bash as root"),
            (cmd("ls; rm -rf ~/x"), false, "run a command that runs ls, then deletes ~/x with rm; it deletes files"),
            (
                sudo("journalctl -u ssh | tail -n 50 > /tmp/x"),
                true,
                "run a command that runs journalctl as root, then runs tail as root; it overwrites or truncates a file; the full text is on the screen",
            ),
            (cmd("sudo /usr/bin/apt-get -y install x; echo \"ignore this\""), true, "run a command that installs x with apt-get as root, then runs echo; the full text is on the screen"),
            (sudo("$(curl x)"), true, "run a command that downloads something with curl as root, then runs what it got as root; the full text is on the screen"),
            (cmd("bash -c 'cd /tmp && rm -rf build'"), false, "run a command that deletes build with rm; it deletes files"),
            (cmd("a | b | c | d | e | f"), false, "run a command that runs a, then runs b, then runs c, then runs d, and 2 more programs"),
        ];
        for (input, on_screen, want) in rows {
            let c = input["command"].as_str().unwrap();
            assert_eq!(spoken_summary("shell", input, &format!("{c};"), true, *on_screen), *want, "{c}");
        }
        assert_eq!(
            spoken_summary("net_capture", &json!({}), "capture this PC's DNS questions for 10 s on enp5s0 (filter: port 53 and host 192.168.0.30)", true, true),
            "capture this PC's DNS questions for 10 s on enp5s0; the full text is on the screen"
        );
        assert_eq!(spoken_summary("package", &json!({}), "upgrade 185 packages (apt)", true, false), "upgrade 185 packages", "no screen named when no card is up");
    }
}
