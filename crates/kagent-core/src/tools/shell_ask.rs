//! What a command line asks every time, in every mode (tools.md section 5, #309; security work): an install (`platform::installs`) or
//! a search of the whole disk (`safety::wide_search`). The shell tool and text typed into a terminal (`terminal` send) use the same
//! check, so the terminal is not a way round it (security review 1 of #309).

/// The shell's assessment `a` of `command` run in `cwd`: an install or a whole-disk search (the working folder counts) asks in every
/// mode, `full` included, before any allow-list entry or remembered rule. A root line already asks every time with its own reason.
pub fn apply(a: &mut crate::tool::CallAssessment, command: &str, cwd: Option<&str>) {
    if !a.privileged {
        if let Some(why) = asks_every_time(command, shell_cwd(cwd).as_deref()) {
            ask_every_time(a, why);
        }
    }
}

/// The card's reason when `command`, run in `cwd`, installs software or searches the whole disk; `None` otherwise.
pub fn asks_every_time(command: &str, cwd: Option<&str>) -> Option<String> {
    crate::platform::installs::install_reason(command).or_else(|| crate::safety::wide_search::reason_in(command, cwd))
}

/// The shell's working folder for a call: its `cwd`, or the daemon's own folder, where a call without one runs.
pub fn shell_cwd(cwd: Option<&str>) -> Option<String> {
    cwd.map(str::to_string).or_else(|| std::env::current_dir().ok().map(|d| d.display().to_string()))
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
        "shell" => asks_every_time(text("command").unwrap_or(""), shell_cwd(text("cwd")).as_deref()).is_some(),
        "terminal" => asks_every_time(text("text").unwrap_or(""), None).is_some(),
        _ => false,
    }
}
