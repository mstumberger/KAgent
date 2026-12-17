//! `message` tool (docs/specs/tools.md section 15): write a chat message to a person in
//! a desktop chat app (Signal, Slack, Teams, WhatsApp, Telegram, Element, Discord...)
//! by focusing its window and typing into the message box. Two steps by default:
//! type (not sent) -> read the exact text back -> send on the user's yes. Messages to
//! people cannot be taken back, so dictation mistakes must be caught before Enter.
//! `send` is enforced here (agent-loop.md A.3): a typed message is sent only when the owner
//! spoke or wrote in this session after it was typed (`owner_turn`).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::exec::exec;
use super::focus::activate_chain;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct MessageTool {
    contract: ToolContract,
}

impl MessageTool {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "message",
                "Write a chat message to a person in a desktop app (Signal, Slack, Teams, WhatsApp, Telegram, Element, Discord) whose conversation is open. `text` must be exactly the words the user dictated for the other person, never the instruction itself ('send this', 'yes', 'tell him'). Default send=false: the text is typed but NOT sent; read it back to the user word for word and ask. After a yes call again with send=true and empty text to press Enter. send is refused until the owner has answered after the text was typed, and send=true with text is refused unless that exact text was typed first.",
                json!({"type":"object","required":["app"],"properties":{
                    "app":{"type":"string","description":"part of the chat app's window title, e.g. Signal"},
                    "text":{"type":"string","description":"the exact message; empty = only press Enter to send what is typed"},
                    "send":{"type":"boolean","description":"press Enter after typing (default false)"}
                }}),
            )
            .mutating(SideEffect::System, Risk::Medium),
        }
    }
}

impl Default for MessageTool {
    fn default() -> Self {
        Self::new()
    }
}

/// What a session typed and did not send, and how many turns of the owner it had by then.
struct Typed {
    app: String,
    text: String,
    turns: u64,
}

#[derive(Default)]
struct Sessions {
    /// Turns of the owner by session (a chat message, a Telegram message, a piece of their speech).
    turns: HashMap<String, u64>,
    typed: HashMap<String, Typed>,
}

static SESSIONS: Mutex<Option<Sessions>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Sessions) -> R) -> R {
    f(SESSIONS.lock().unwrap().get_or_insert_with(Sessions::default))
}

/// The owner spoke or wrote in `session`: a message typed before is now answerable.
pub fn owner_turn(session: &str) {
    with(|s| *s.turns.entry(session.to_string()).or_default() += 1);
}

/// Why `send` is refused, or `None` when the owner answered after the text was typed.
/// `text` is empty for "press Enter to send what is typed".
fn send_refusal(session: &str, app: &str, text: &str) -> Option<ToolOutput> {
    const NEXT: &str = "type it first (send=false), read it back to the owner and wait for their yes";
    with(|s| {
        let turns = s.turns.get(session).copied().unwrap_or(0);
        match s.typed.get(session) {
            None => Some(ToolOutput::not_done("nothing was sent: no message was typed in this session", NEXT)),
            Some(t) if !text.is_empty() && (t.text != text || t.app != app) => Some(ToolOutput::not_done("nothing was sent: this is not the text that was typed and read back", NEXT)),
            Some(t) if turns <= t.turns => Some(ToolOutput::not_done("nothing was sent: the owner has not answered since the text was typed", "read the typed text back, wait for their yes, then call send again")),
            Some(_) => None,
        }
    })
}

fn remember_typed(session: &str, app: &str, text: &str) {
    with(|s| {
        let turns = s.turns.get(session).copied().unwrap_or(0);
        s.typed.insert(session.to_string(), Typed { app: app.to_string(), text: text.to_string(), turns });
    });
}

fn forget_typed(session: &str) {
    with(|s| {
        s.typed.remove(session);
    });
}

/// xdotool commands, run in order (pure, tested). `type` must be last in its command
/// (it takes all remaining arguments as text), so Enter is a separate command.
pub fn message_argv(app: &str, text: &str, send: bool) -> Result<Vec<Vec<String>>, String> {
    if app.trim().is_empty() || app.len() > 80 {
        return Err("app (window title, e.g. Signal) required".into());
    }
    if text.is_empty() && !send {
        return Err("give text to type, or send=true to send what is already typed".into());
    }
    if text.chars().count() > 4000 {
        return Err("message too long (max 4000 characters)".into());
    }
    let mut v = vec!["xdotool".to_string()];
    v.extend(activate_chain(app));
    // Let the app focus its message box after the window activates.
    v.extend(["sleep".into(), "0.3".into()]);
    if !text.is_empty() {
        // Newlines in dictated text would send early in most chat apps: Shift+Enter is
        // not portable, so join lines with spaces.
        let one_line = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        v.extend(["type".into(), "--delay".into(), "8".into(), "--".into(), one_line]);
    }
    let mut cmds = vec![v];
    if send {
        cmds.push(super::focus::enter_cmd());
    }
    Ok(cmds)
}

#[async_trait]
impl Tool for MessageTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let app = input.get("app").and_then(Value::as_str).unwrap_or("");
        let text = input.get("text").and_then(Value::as_str).unwrap_or("");
        let send = input.get("send").and_then(Value::as_bool).unwrap_or(false);
        let summary = match (text.is_empty(), send) {
            (true, _) => format!("{app}: send the typed message"),
            (false, false) => format!("{app}: type (not send) \"{}\"", crate::util::truncate_str(text, 200)),
            (false, true) => format!("{app}: type and SEND \"{}\"", crate::util::truncate_str(text, 200)),
        };
        // "Allow for this session" covers this app (each message still shows its text).
        CallAssessment::from_contract(&self.contract, summary, format!("message {app}"))
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        if crate::platform::wayland() {
            return Ok(ToolOutput::error("message needs X11 (xdotool); on Wayland use windows activate + input"));
        }
        if super::xdg::which("xdotool").is_none() {
            return Ok(ToolOutput::error(format!("xdotool is not installed: {}", crate::platform::install_cmd("xdotool"))));
        }
        let app = input.get("app").and_then(Value::as_str).unwrap_or("");
        let text = input.get("text").and_then(Value::as_str).unwrap_or("");
        let send = input.get("send").and_then(Value::as_bool).unwrap_or(false);
        let argv = match message_argv(app, text, send) {
            Ok(a) => a,
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        if send {
            if let Some(refused) = send_refusal(&ctx.session_id, app, text) {
                return Ok(refused);
            }
        }
        let mut r = exec(&ctx, &argv[0]).run().await?;
        for cmd in argv.iter().skip(1) {
            if !r.success() {
                break;
            }
            r = exec(&ctx, cmd).run().await?;
        }
        if !r.success() {
            return Ok(ToolOutput::error(if r.stdout.trim().is_empty() && r.stderr.trim().is_empty() {
                format!("no window titled like '{app}' (is the chat open? windows list shows titles)")
            } else {
                r.render()
            }));
        }
        if send {
            forget_typed(&ctx.session_id);
        } else {
            remember_typed(&ctx.session_id, app, text);
        }
        Ok(ToolOutput::ok(match (text.is_empty(), send) {
            (true, _) => format!("pressed Enter in {app}: the typed message was sent"),
            (false, false) => format!("typed into {app}, NOT sent yet: \"{text}\". Read this exact text back to the user and ask; on yes call message with send=true and empty text."),
            (false, true) => format!("sent to {app}: \"{text}\""),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_steps() {
        let a = message_argv("Signal", "Hello\nfrom KAgent", false).unwrap();
        assert_eq!(a.len(), 1, "not sent by default");
        assert_eq!(&a[0][1..8], &["search", "--limit", "1", "--name", "Signal", "windowactivate", "--sync"]);
        assert_eq!(a[0].last().unwrap(), "Hello from KAgent", "type is the last command of its chain");
        let s = message_argv("Signal", "hi", true).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1], vec!["xdotool", "sleep", "0.5", "key", "Return"], "Enter is its own command, never typed as text");
        assert!(message_argv("Signal", "", false).is_err());
        assert!(message_argv("", "hi", false).is_err());
        let t = MessageTool::new();
        assert!(t.assess(&json!({"app":"Signal","text":"hi","send":true})).summary.contains("SEND \"hi\""));
        assert_eq!(t.assess(&json!({"app":"Signal","text":"x"})).rule_key, "message Signal");
    }

    /// agent-loop.md A.3: `send` needs an owner turn between the typing and the send.
    #[test]
    fn send_needs_the_owners_turn_after_the_typing() {
        let (s, other) = ("msg-test-a", "msg-test-b");
        owner_turn(s);
        let refused = send_refusal(s, "Signal", "").unwrap();
        assert_eq!((refused.kind, refused.content.as_str()), (crate::tool::ResultKind::NotDone, "not done: nothing was sent: no message was typed in this session. Next: type it first (send=false), read it back to the owner and wait for their yes."));
        remember_typed(s, "Signal", "I am late");
        assert!(send_refusal(s, "Signal", "").unwrap().content.contains("has not answered"), "typed, no turn in between: refused");
        assert!(send_refusal(s, "Signal", "I am late").unwrap().content.contains("has not answered"), "also with the text");
        owner_turn(other);
        assert!(send_refusal(s, "Signal", "").unwrap().content.contains("has not answered"), "another session's turn does not count");
        assert!(send_refusal(other, "Signal", "").unwrap().content.contains("no message was typed"), "nor does another session's typing");
        owner_turn(s);
        assert!(send_refusal(s, "Signal", "").is_none(), "the owner answered: Enter may be pressed");
        assert!(send_refusal(s, "Signal", "I am late").is_none(), "the same text may be sent");
        assert!(send_refusal(s, "Signal", "I am early").unwrap().content.contains("not the text that was typed"), "changed text is refused");
        assert!(send_refusal(s, "Slack", "I am late").unwrap().content.contains("not the text"), "so is another app");
        forget_typed(s);
        assert!(send_refusal(s, "Signal", "").unwrap().content.contains("no message was typed"), "a send clears the state");
        // Typing again replaces it, with a new count.
        remember_typed(s, "Signal", "again");
        assert!(send_refusal(s, "Signal", "").unwrap().content.contains("has not answered"));
    }
}
