//! The commands of the chat (bots.md section 11): what a text asks for, the list Telegram's "/" menu shows, and the help.

/// The commands registered with Telegram's "/" menu for the owner's chat: (name, what it does).
pub const COMMANDS: [(&str, &str); 15] = [
    ("menu", "Show the menu"),
    ("runs", "Runs: running and recent"),
    ("run", "Start a run"),
    ("sessions", "Pick the conversation messages go to"),
    ("new", "Start a fresh conversation"),
    ("model", "Pick the model"),
    ("status", "Health, open alerts, running turns"),
    ("alerts", "Open alerts"),
    ("doctor", "The doctor's lines"),
    ("tickets", "Open tickets; /ticket <text> adds one"),
    ("markets", "The watchlist with prices"),
    ("events", "Recent market events"),
    ("stop", "Stop every running turn"),
    ("cancel", "Leave what the bot waits for"),
    ("help", "The list of commands"),
];

pub const HELP: &str = "Commands:\n/menu - the menu as buttons\n/runs - runs, running and recent\n/run - start a run\n/cancel - leave what I wait for\n/sessions - pick the conversation messages go to\n/new - a new conversation\n/model - pick the model\n/status - health, open alerts, running turns\n/alerts - open alerts\n/doctor - the doctor's lines\n/tickets - open tickets\n/ticket <text> - add a ticket\n/markets - the watchlist with prices\n/events - recent market events\n/stop - stop every running turn\n/help - this list\n\nAnything else goes to KAgent as a message. Voice notes are read when a speech-to-text provider is set (Settings -> Voice), or a Gemini model is enabled.";

/// What a message of the chat asks for. A command may name the bot (`/status@my_bot`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Start(Option<String>),
    New,
    Status,
    Stop,
    Help,
    Menu,
    Sessions,
    Model,
    Alerts,
    Doctor,
    Tickets,
    Markets,
    Events,
    Runs,
    Run,
    Cancel,
    /// `/ticket <text>`: the text may be empty.
    Ticket(String),
    /// A command this bot does not have: the menu answers.
    Unknown(String),
    /// Free text: a turn.
    Text(String),
    /// A command that names another bot.
    Other,
}

/// A word that can be a command: lower-case letters, digits and `_`, as Telegram has them.
fn is_name(word: &str) -> bool {
    !word.is_empty() && word.len() <= 32 && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `command(text, bot_username)`: the command of a message. A text that starts with `/` but is a path (`/etc/hosts`) is text.
pub fn command(text: &str, bot_username: &str) -> Command {
    let text = text.trim();
    let Some(after_slash) = text.strip_prefix('/') else {
        return Command::Text(text.to_string());
    };
    let word = after_slash.split_whitespace().next().unwrap_or("");
    let (name, bot) = word.split_once('@').unwrap_or((word, ""));
    if !bot.is_empty() && !bot_username.is_empty() && !bot.eq_ignore_ascii_case(bot_username) {
        return Command::Other;
    }
    let name = name.to_ascii_lowercase();
    if !is_name(&name) {
        return Command::Text(text.to_string());
    }
    let rest = text[word.len() + 1..].trim();
    match name.as_str() {
        "start" => Command::Start(rest.split_whitespace().next().map(str::to_string)),
        "new" => Command::New,
        "status" => Command::Status,
        "stop" => Command::Stop,
        "help" => Command::Help,
        "menu" => Command::Menu,
        "sessions" => Command::Sessions,
        "model" => Command::Model,
        "alerts" => Command::Alerts,
        "doctor" => Command::Doctor,
        "tickets" => Command::Tickets,
        "markets" => Command::Markets,
        "events" => Command::Events,
        "runs" => Command::Runs,
        "run" => Command::Run,
        "cancel" => Command::Cancel,
        "ticket" => Command::Ticket(rest.to_string()),
        _ => Command::Unknown(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_command_is_known_and_help_lists_it() {
        for (name, _) in COMMANDS {
            assert!(!matches!(command(&format!("/{name}"), "b"), Command::Unknown(_) | Command::Text(_)), "{name}");
            assert!(HELP.contains(&format!("/{name}")), "{name} is in the help");
        }
        assert_eq!(command("/ticket buy milk", "b"), Command::Ticket("buy milk".into()));
        assert_eq!(command("/ticket", "b"), Command::Ticket(String::new()));
        assert_eq!(command("/foo bar", "b"), Command::Unknown("foo".into()), "an unknown command gets the menu, not the agent");
        assert_eq!(command("/STATUS", "b"), Command::Status);
        assert_eq!(command("/etc/hosts what is this", "b"), Command::Text("/etc/hosts what is this".into()), "a path is text");
        assert_eq!(command("/", "b"), Command::Text("/".into()));
        assert!(COMMANDS.iter().all(|(n, d)| is_name(n) && !d.is_empty() && d.len() <= 256));
    }
}
