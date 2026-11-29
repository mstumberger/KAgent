//! The stored form of an import (import.md section 3): entries folded into messages, capped, redacted, written one line at a time
//! and hashed as they go. A tool call and its result become text of the assistant's message; no message ever holds a tool call.

use std::io::{self, Write};

use kagent_core::protocol::{Message, Role as MsgRole};
use sha2::{Digest, Sha256};

use super::model::{Entry, Part, Role};

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// A piece of text of a message.
    pub text: usize,
    pub input: usize,
    pub result: usize,
    /// A whole message.
    pub message: usize,
    /// Messages of one session.
    pub messages: usize,
}

pub const LIMITS: Limits = Limits { text: 20_000, input: 1_000, result: 4_000, message: 40_000, messages: 20_000 };

#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// Messages written.
    pub messages: usize,
    /// The hash of every line written.
    pub hash: String,
    /// Messages not written because the session is over its cap.
    pub cut_messages: usize,
    /// The first words of the first message of the owner, for a title.
    pub first_user: Option<String>,
}

pub struct Builder<'a, W: Write> {
    out: W,
    hasher: Sha256,
    /// The prefix of a tool's name: `claude`, `zcode`.
    source: &'a str,
    redact: &'a dyn Fn(&str) -> String,
    limits: Limits,
    cur: Option<(MsgRole, String)>,
    count: usize,
    over: usize,
    first_user: Option<String>,
}

/// Cut to `max` characters, with a note of how much went.
fn cap(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n[cut: {} characters]", n - max)
}

/// Control characters other than the line break and the tab are taken out (a NUL or an escape sequence in a transcript).
fn clean(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect()
}

impl<'a, W: Write> Builder<'a, W> {
    pub fn new(out: W, source: &'a str, redact: &'a dyn Fn(&str) -> String, limits: Limits) -> Self {
        Self { out, hasher: Sha256::new(), source, redact, limits, cur: None, count: 0, over: 0, first_user: None }
    }

    fn text(&self, text: &str, max: usize) -> String {
        cap(&(self.redact)(&clean(text)), max)
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some((role, mut content)) = self.cur.take() else { return Ok(()) };
        if self.count >= self.limits.messages {
            self.over += 1;
            return Ok(());
        }
        if content.chars().count() > self.limits.message {
            content = cap(&content, self.limits.message);
        }
        if role == MsgRole::User && self.first_user.is_none() {
            self.first_user = Some(content.lines().next().unwrap_or("").chars().take(80).collect::<String>().trim().to_string()).filter(|t| !t.is_empty());
        }
        let message = if role == MsgRole::User { Message::user(content) } else { Message::assistant(content, vec![]) };
        let mut line = serde_json::to_vec(&message).map_err(io::Error::other)?;
        line.push(b'\n');
        self.hasher.update(&line);
        self.out.write_all(&line)?;
        self.count += 1;
        Ok(())
    }

    fn add(&mut self, role: MsgRole, text: String) -> io::Result<()> {
        match &mut self.cur {
            Some((r, content)) if *r == role => {
                content.push_str(if role == MsgRole::User { "\n" } else { "\n\n" });
                content.push_str(&text);
            }
            _ => {
                self.flush()?;
                self.cur = Some((role, text));
            }
        }
        Ok(())
    }

    pub fn push(&mut self, e: Entry) -> io::Result<()> {
        let l = self.limits;
        match (e.role, e.part) {
            (Role::User, Part::Text(t)) => {
                let t = self.text(&t, l.text);
                self.add(MsgRole::User, t)
            }
            (Role::User, Part::Image) => self.add(MsgRole::User, "[image]".into()),
            (_, Part::Text(t)) => {
                let t = self.text(&t, l.text);
                self.add(MsgRole::Assistant, t)
            }
            (_, Part::Image) => self.add(MsgRole::Assistant, "[image]".into()),
            (_, Part::ToolCall { name, input }) => {
                let t = format!("[tool call {}:{}] {}", self.source, self.text(&name, 80), self.text(&input, l.input));
                self.add(MsgRole::Assistant, t)
            }
            (_, Part::ToolResult { name, text, is_error }) => {
                let t = format!("[tool result {}:{}{}] {}", self.source, self.text(&name, 80), if is_error { ", error" } else { "" }, self.text(&text, l.result));
                self.add(MsgRole::Assistant, t)
            }
        }
    }

    pub fn finish(mut self) -> io::Result<Built> {
        self.flush()?;
        if self.over > 0 {
            let note = Message::assistant(format!("[cut: {} more messages]", self.over), vec![]);
            let mut line = serde_json::to_vec(&note).map_err(io::Error::other)?;
            line.push(b'\n');
            self.hasher.update(&line);
            self.out.write_all(&line)?;
            self.count += 1;
        }
        self.out.flush()?;
        Ok(Built { messages: self.count, hash: self.hasher.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect(), cut_messages: self.over, first_user: self.first_user })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(entries: Vec<Entry>, limits: Limits) -> (Vec<Message>, Built) {
        let mut out = Vec::new();
        let redact = |t: &str| super::super::redact::secrets(t);
        let mut b = Builder::new(&mut out, "claude", &redact, limits);
        for e in entries {
            b.push(e).unwrap();
        }
        let built = b.finish().unwrap();
        (String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect(), built)
    }

    fn e(role: Role, part: Part) -> Entry {
        Entry { role, part, at: None }
    }

    #[test]
    fn tool_calls_and_results_become_text_of_the_assistant_and_no_message_holds_a_call() {
        let (messages, built) = build(
            vec![
                e(Role::User, Part::Text("run it".into())),
                e(Role::User, Part::Image),
                e(Role::Assistant, Part::Text("ok".into())),
                e(Role::Assistant, Part::ToolCall { name: "Bash".into(), input: r#"{"command":"ls"}"#.into() }),
                e(Role::User, Part::ToolResult { name: "Bash".into(), text: "a\nb".into(), is_error: true }),
                e(Role::Assistant, Part::Text("done".into())),
                e(Role::User, Part::Text("thanks".into())),
            ],
            LIMITS,
        );
        let texts: Vec<(&MsgRole, &str)> = messages.iter().map(|m| (&m.role, m.content.as_str())).collect();
        assert_eq!(texts[0], (&MsgRole::User, "run it\n[image]"), "an image and its text are one message of the owner");
        assert_eq!(texts[1], (&MsgRole::Assistant, "ok\n\n[tool call claude:Bash] {\"command\":\"ls\"}\n\n[tool result claude:Bash, error] a\nb\n\ndone"));
        assert_eq!(texts[2], (&MsgRole::User, "thanks"));
        assert!(messages.iter().all(|m| m.tool_calls.is_empty() && m.tool_call_id.is_none() && m.tool_name.is_none()), "nothing that could run");
        assert_eq!((built.messages, built.first_user.as_deref()), (3, Some("run it")));
    }

    #[test]
    fn caps_leave_a_note_secrets_go_and_the_hash_follows_the_text() {
        let limits = Limits { text: 20, input: 10, result: 15, message: 1000, messages: 3 };
        let entries = |secret: &str| {
            vec![
                e(Role::User, Part::Text("x".repeat(50))),
                e(Role::Assistant, Part::ToolCall { name: "Bash".into(), input: "y".repeat(25) }),
                e(Role::User, Part::ToolResult { name: "Bash".into(), text: format!("key {secret}"), is_error: false }),
                e(Role::User, Part::Text("second".into())),
                e(Role::Assistant, Part::Text("third".into())),
                e(Role::User, Part::Text("fourth".into())),
                e(Role::Assistant, Part::Text("fifth".into())),
            ]
        };
        let (messages, built) = build(entries("ghp_0123456789abcdefghijklmnopqrstuvwxyzAB"), limits);
        assert!(messages[0].content.ends_with("[cut: 30 characters]") && messages[0].content.starts_with(&"x".repeat(20)));
        assert!(messages[1].content.contains(&format!("{}\n[cut: 15 characters]", "y".repeat(10))));
        assert!(!messages[1].content.contains("ghp_"), "the secret is gone before anything is stored");
        assert_eq!(built.messages, 4, "three messages and the note");
        assert_eq!(built.cut_messages, 3);
        assert_eq!(messages.last().unwrap().content, "[cut: 3 more messages]");
        let (_, again) = build(entries("ghp_0123456789abcdefghijklmnopqrstuvwxyzAB"), limits);
        assert_eq!(again.hash, built.hash, "the same text is the same hash");
        let (_, other) = build(entries("different"), limits);
        assert_ne!(other.hash, built.hash);
    }
}
