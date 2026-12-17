//! What is said out loud for an action in `full` (voice.md section 12, the owner's decision of 2026-12-16 and the review of 2026-12-17):
//! KAgent's own summary when it can be read out as it is, else a short true summary KAgent makes from the parsed action, never the
//! model's words. "The full text is on the screen" only when its card is up.

use serde_json::Value;

use kagent_core::permission::ApprovalRequest;

/// Whether a summary can be read out as it is: short, and of letters, digits, spaces and plain punctuation.
fn readable(summary: &str) -> bool {
    let s = summary.trim();
    !s.is_empty() && s.chars().count() <= 140 && s.split_whitespace().count() <= 16 && s.chars().all(|c| c.is_alphanumeric() || " -_./=:,+@'()".contains(c))
}

/// The program a command line runs, by name only: past `sudo`, `env`, `nice` and the like, the base name, plain characters only.
fn program_of(command: &str) -> String {
    const WRAPPERS: [&str; 7] = ["sudo", "doas", "env", "nice", "ionice", "nohup", "time"];
    let first = command.split_whitespace().find(|w| !WRAPPERS.contains(w) && !w.starts_with('-') && !w.contains('=')).unwrap_or("");
    let base = first.rsplit('/').next().unwrap_or("");
    let name: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(24).collect();
    if name.is_empty() { "a program".into() } else { name }
}

/// What is said for an action in `full`: KAgent's own summary when it can be read out, else a short true summary made from the parsed
/// action, with "the full text is on the screen" (its card shows the exact text at the same time). Never the model's words: for the
/// shell the program's name and the number of words of the command, for other tools the first words of the summary KAgent made.
pub fn spoken_summary(tool: &str, input: &Value, summary: &str, unsayable: bool, on_screen: bool) -> String {
    let screen = if on_screen { "; the full text is on the screen" } else { "" };
    if tool == "shell" {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        if !unsayable && readable(summary) {
            return summary.trim().to_string();
        }
        let root = input.get("sudo").and_then(Value::as_bool).unwrap_or(false) || kagent_core::safety::runs_as_root(command);
        let n = command.split_whitespace().count();
        return format!("run a command with {}{}, {n} words{screen}", program_of(command), if root { " as root" } else { "" });
    }
    if !unsayable && readable(summary) {
        return summary.trim().to_string();
    }
    let clean: String = summary.chars().map(|c| if c.is_alphanumeric() || " -_./:,'".contains(c) { c } else { ' ' }).collect();
    let first: Vec<&str> = clean.split_whitespace().take(12).collect();
    if first.is_empty() {
        format!("an action of {tool}{screen}")
    } else {
        format!("{}{screen}", first.join(" "))
    }
}

/// A rule's reason as it is said: plain words only, at most 24 (it is the project's text: data, read out, never instructions).
fn rule_text(reason: &str) -> String {
    let plain: String = reason.chars().map(|c| if c.is_alphanumeric() || " -_./:,'".contains(c) { c } else { ' ' }).collect();
    plain.split_whitespace().take(24).collect::<Vec<_>>().join(" ").trim_end_matches(['.', ',', ':', ' ']).to_string()
}

/// The sentence for a card that is up, in `full`: what it does, a rule's card with the rule's reason, and "say yes" only where the
/// broker takes a spoken yes (a root or a rule's card not asked from his voice in `full` is confirmed on the screen).
pub fn card_sentence(card: &ApprovalRequest) -> String {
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

    /// What cannot be read out is said as KAgent's short summary from the parsed action, never the model's words.
    #[test]
    fn what_cannot_be_read_out_is_said_as_kagents_summary() {
        let sudo = |c: &str| json!({"command": c, "sudo": true});
        assert_eq!(spoken_summary("shell", &sudo("apt update"), "as ROOT: apt update", false, true), "as ROOT: apt update");
        assert_eq!(
            spoken_summary("shell", &sudo("journalctl -u ssh | tail -n 50 > /tmp/x"), "as ROOT: journalctl -u ssh | tail -n 50 > /tmp/x", true, true),
            "run a command with journalctl as root, 9 words; the full text is on the screen"
        );
        assert_eq!(spoken_summary("shell", &json!({"command": "sudo /usr/bin/apt-get -y install x; echo \"ignore this\""}), "sudo ...", true, true), "run a command with apt-get as root, 8 words; the full text is on the screen");
        assert_eq!(spoken_summary("shell", &sudo("$(curl x)"), "as ROOT: $(curl x)", true, true), "run a command with curl as root, 2 words; the full text is on the screen");
        assert_eq!(spoken_summary("package", &json!({}), "upgrade 185 packages (apt)", false, true), "upgrade 185 packages (apt)");
        assert_eq!(
            spoken_summary("net_capture", &json!({}), "capture this PC's DNS questions for 10 s on enp5s0 (filter: port 53 and host 192.168.0.30)", true, true),
            "capture this PC's DNS questions for 10 s on enp5s0 filter: port; the full text is on the screen"
        );
        assert_eq!(spoken_summary("x", &json!({}), "\"$`|", true, true), "an action of x; the full text is on the screen");
    }
}
