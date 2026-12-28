//! What a command line asks every time, in every mode (tools.md section 5, #309; security work): an install (`platform::installs`) or
//! a search of the whole disk (`safety::wide_search`). The shell tool and text typed into a terminal (`terminal` send) use the same
//! check, so the terminal is not a way round it (security review 1 of #309). A cluster command too (`safety::cluster`, kubernetes.md
//! section 8), which also never runs where nobody watches.

/// The shell's assessment `a` of `command` run in `cwd`: an install or a whole-disk search (the working folder counts) asks in every
/// mode, `full` included, before any allow-list entry or remembered rule. A root line already asks every time with its own reason.
pub fn apply(a: &mut crate::tool::CallAssessment, command: &str, cwd: Option<&str>) {
    if !a.privileged {
        let project = crate::model::current_project();
        if let Some(why) = asks_every_time(command, shell_cwd(cwd).as_deref(), project.as_deref()) {
            ask_every_time(a, why);
        }
        // KAgent's own Talk, a recorder, or KAgent's own bus: the microphone is the owner's (voice-audio.md section 4, rule 1).
        if let Some(why) = crate::safety::talk::mic_reason(command) {
            ask_every_time(a, why);
            a.owner_only = true;
        }
    }
    if crate::safety::cluster::reason(command, shell_cwd(cwd).as_deref()).is_some() {
        only_attended(a);
    }
}

/// A cluster command is asked in every mode and refused in a task, a workflow, a trigger and a subagent, also as root (whose card keeps
/// its own reason).
pub fn only_attended(a: &mut crate::tool::CallAssessment) {
    a.full_asks = true;
    a.attended_only = true;
    a.read_only = false;
    a.needs_approval = true;
}

/// The reason on the card of a line whose shell runs text from its input that cannot be read first (`curl x | sh`).
pub const UNREAD_INPUT: &str = "runs text that cannot be read first: asks every time";

/// The card's reason when `command`, run in `cwd` for a conversation with the project root `project`, installs software, searches the
/// whole disk or feeds a shell text that cannot be read first (security reviews 2 and 3 of #309); `None` otherwise.
pub fn asks_every_time(command: &str, cwd: Option<&str>, project: Option<&str>) -> Option<String> {
    crate::platform::installs::install_reason_in(command, crate::platform::venv::Place { cwd, project })
        .or_else(|| crate::safety::wide_search::reason_in(command, cwd))
        .or_else(|| crate::safety::programs(command).iter().any(|p| p.unread_input).then(|| UNREAD_INPUT.to_string()))
        .or_else(|| crate::safety::talk::mic_reason(command))
        .or_else(|| crate::safety::cluster::reason(command, cwd))
}

/// The shell's working folder for a call: its `cwd`, or the conversation's folder, where a call without one runs (tools.md section 5).
pub fn shell_cwd(cwd: Option<&str>) -> Option<String> {
    Some(crate::agent::hooks::protect::command_folder(cwd).display().to_string())
}

/// Mark `a` as asked in every mode with `why`: a card before any allow-list entry, rule or override, never read-only.
/// By voice the question is KAgent's sentence from `why`, never the command as the model wrote it (`kagent_says`).
pub fn ask_every_time(a: &mut crate::tool::CallAssessment, why: String) {
    a.full_asks = true;
    a.kagent_says = true;
    a.read_only = false;
    a.needs_approval = true;
    a.ask_reason = Some(why);
}

/// Whether a card of `tool` with `input` is an install or a whole-disk search (`shell`, or text typed by `terminal`): such a card is
/// answered on the desktop or by voice, never from Telegram (bots.md section 4; security review 1 of #309).
pub fn card_asks_every_time(tool: &str, input: &serde_json::Value) -> bool {
    let text = |k: &str| input.get(k).and_then(serde_json::Value::as_str);
    match tool {
        "shell" => asks_every_time(text("command").unwrap_or(""), shell_cwd(text("cwd")).as_deref(), None).is_some(),
        "terminal" => asks_every_time(text("text").unwrap_or(""), None, None).is_some(),
        _ => false,
    }
}
