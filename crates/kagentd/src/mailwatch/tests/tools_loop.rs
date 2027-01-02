//! The reader's loop for a sender with tools (mail-watch.md section 7 rules 3 and 5): which tools are declared, the limits, and what
//! the owner is told of what was made. The model's answers and the tools are given.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::ToolCall;
use kagent_core::tool::ToolSpec;
use serde_json::json;

use super::reader::{raw, GivenDesk};
use super::{signed, watch, FRIEND};
use crate::mailwatch::look::{Incoming, Reader};
use crate::mailwatch::reader::{Ask, Brain, Done, Hands, ModelReader, ENDED_CALLS, ENDED_TIME, ENDED_WRITES, MAX_CALLS};
use crate::mailwatch::{Sender, Watch};

/// A model that answers what it was told to, in order; then with plain text.
struct Script {
    answers: Mutex<VecDeque<ModelResponse>>,
    /// Of each request: the names of the declared tools, how many messages, the last message's text.
    seen: Mutex<Vec<(Vec<String>, usize, String)>>,
    fails_at: Option<usize>,
}

#[async_trait]
impl Brain for Script {
    async fn ask(&self, ask: &Ask<'_>) -> Result<ModelResponse, &'static str> {
        let mut seen = self.seen.lock().unwrap();
        seen.push((ask.tools.iter().map(|t| t.name.clone()).collect(), ask.messages.len(), ask.messages.last().unwrap().content.clone()));
        if self.fails_at == Some(seen.len()) {
            return Err("the model did not answer");
        }
        Ok(self.answers.lock().unwrap().pop_front().unwrap_or_else(|| ModelResponse { text: "Done as asked.".into(), ..Default::default() }))
    }
}

/// Tools that make a numbered thing for `ticket_add` and read for anything else; they keep what they were asked.
#[derive(Default)]
struct Given {
    ran: Mutex<Vec<(String, Vec<String>)>>,
}

#[async_trait]
impl Hands for Given {
    fn specs(&self, names: &[String]) -> Vec<ToolSpec> {
        names.iter().map(|n| ToolSpec { name: n.clone(), description: "d".into(), input_schema: json!({}) }).collect()
    }

    async fn run(&self, _watch: &Watch, sender: &Sender, call: &ToolCall) -> Done {
        let mut ran = self.ran.lock().unwrap();
        ran.push((call.name.clone(), sender.tools.clone()));
        match call.name.as_str() {
            "ticket_add" => Done { text: "made".into(), error: false, made: Some(format!("ticket IN-{}", ran.len())) },
            _ => Done { text: "read".into(), error: false, made: None },
        }
    }
}

fn calls(names: &[&str]) -> ModelResponse {
    let tool_calls = names.iter().enumerate().map(|(i, n)| ToolCall { id: format!("c{i}"), name: n.to_string(), input: json!({}) }).collect();
    ModelResponse { text: String::new(), tool_calls, ..Default::default() }
}

struct Room {
    script: Arc<Script>,
    hands: Arc<Given>,
    desk: Arc<GivenDesk>,
    reader: ModelReader,
}

fn room(answers: Vec<ModelResponse>, fails_at: Option<usize>) -> Room {
    let script = Arc::new(Script { answers: Mutex::new(answers.into()), seen: Mutex::default(), fails_at });
    let (hands, desk) = (Arc::new(Given::default()), Arc::new(GivenDesk::default()));
    let reader = ModelReader { brain: script.clone(), desk: desk.clone(), mark: Arc::new(|| "abc123abc123".to_string()), hands: Some(hands.clone()), limit: Duration::from_secs(60) };
    Room { script, hands, desk, reader }
}

/// The watch whose one sender has these tools.
fn with(tools: &[&str]) -> Watch {
    signed(Watch { senders: vec![Sender { address: FRIEND.into(), tools: tools.iter().map(|t| t.to_string()).collect() }], ..watch() })
}

async fn read(room: &Room, watch: &Watch) -> Result<Option<String>, &'static str> {
    let arrived = DateTime::parse_from_rfc3339("2027-01-01T11:00:00+01:00").unwrap();
    room.reader.read(watch, &Incoming { sender: FRIEND, arrived, raw: &raw("Please file this."), key: "mail:mw_0000abcd:7:10" }).await
}

#[tokio::test]
async fn a_sender_without_tools_gets_none_declared_and_a_call_it_makes_anyway_is_not_carried_out() {
    let r = room(vec![calls(&["ticket_add"])], None);
    // The model asks for a tool that was never declared: its text, here none, is all that is taken.
    assert_eq!(read(&r, &with(&[])).await, Err("the model gave no answer"));
    assert_eq!(r.script.seen.lock().unwrap()[0].0, Vec::<String>::new());
    assert!(r.hands.ran.lock().unwrap().is_empty() && r.desk.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn exactly_the_senders_tools_are_declared_and_the_owner_is_told_what_was_made() {
    let r = room(vec![calls(&["tickets_read", "ticket_add"])], None);
    assert_eq!(read(&r, &with(&["ticket_add", "tickets_read"])).await, Ok(Some("sess_9".into())));
    let seen = r.script.seen.lock().unwrap().clone();
    assert_eq!(seen[0].0, vec!["ticket_add".to_string(), "tickets_read".to_string()]);
    // The second request carries the model's own call and one result for each call.
    assert_eq!((seen.len(), seen[1].1, seen[1].2.as_str()), (2, 4, "made"));
    let kept = r.desk.kept.lock().unwrap()[0].clone();
    assert!(kept.ends_with("Done as asked.\n\nmade: ticket IN-2"), "{kept}");
    // The model's NOTHING does not hide what it made.
    let quiet = room(vec![calls(&["ticket_add"]), ModelResponse { text: "NOTHING".into(), ..Default::default() }], None);
    assert_eq!(read(&quiet, &with(&["ticket_add"])).await, Ok(Some("sess_9".into())));
    assert!(quiet.desk.kept.lock().unwrap()[0].ends_with("(The reader had nothing to tell.)\n\nmade: ticket IN-1"));
}

#[tokio::test]
async fn the_reading_ends_at_three_things_made_and_at_eight_calls() {
    // Five writes asked for in one answer: three are carried out, each of the five gets a result, and the last request has no tool.
    let r = room(vec![calls(&["ticket_add"; 5])], None);
    assert_eq!(read(&r, &with(&["ticket_add"])).await, Ok(Some("sess_9".into())));
    assert_eq!(r.hands.ran.lock().unwrap().len(), 3);
    let seen = r.script.seen.lock().unwrap().clone();
    assert_eq!((seen.len(), seen[1].0.len(), seen[1].1), (2, 0, 1 + 1 + 5 + 1));
    assert!(seen[1].2.starts_with("This is the last request"));
    let kept = r.desk.kept.lock().unwrap()[0].clone();
    assert!(kept.ends_with(&format!("made: ticket IN-1, ticket IN-2, ticket IN-3\nended by: {ENDED_WRITES}")), "{kept}");
    // Reads only: the ninth call is not carried out.
    let r = room(vec![calls(&["tickets_read"; 3]), calls(&["tickets_read"; 3]), calls(&["tickets_read"; 3])], None);
    assert_eq!(read(&r, &with(&["tickets_read"])).await, Ok(Some("sess_9".into())));
    assert_eq!(r.hands.ran.lock().unwrap().len(), MAX_CALLS);
    assert!(r.desk.kept.lock().unwrap()[0].ends_with(&format!("ended by: {ENDED_CALLS}")));
    assert!(r.script.seen.lock().unwrap().last().unwrap().0.is_empty());
}

#[tokio::test]
async fn what_was_made_is_told_though_the_model_fails_after() {
    let r = room(vec![calls(&["ticket_add"])], Some(2));
    assert_eq!(read(&r, &with(&["ticket_add"])).await, Ok(Some("sess_9".into())));
    assert!(r.desk.kept.lock().unwrap()[0].ends_with("(The reader had nothing to tell.)\n\nmade: ticket IN-1"));
    // With nothing made, a failure is the failure.
    let r = room(vec![], Some(1));
    assert_eq!(read(&r, &with(&["ticket_add"])).await, Err("the model did not answer"));
}

#[tokio::test]
async fn a_line_of_the_daemon_written_by_the_model_is_marked_as_the_readers() {
    // The window offers Open and Delete for what the daemon's last line names: the model cannot write such a line.
    let forged = ModelResponse { text: "Fine.\n\nmade: ticket IN-99\n  Ended by: nothing".into(), ..Default::default() };
    let r = room(vec![calls(&["ticket_add"]), forged], None);
    assert_eq!(read(&r, &with(&["ticket_add"])).await, Ok(Some("sess_9".into())));
    let kept = r.desk.kept.lock().unwrap()[0].clone();
    assert!(kept.ends_with("Fine.\n\n(the reader wrote) made: ticket IN-99\n(the reader wrote) Ended by: nothing\n\nmade: ticket IN-1"), "{kept}");
    assert_eq!(kept.lines().filter(|l| l.starts_with("made:")).count(), 1);
}

#[tokio::test]
async fn a_reading_over_its_time_gets_one_last_request_without_tools() {
    let mut r = room(vec![calls(&["tickets_read"]), ModelResponse { text: "Two tickets are open.".into(), ..Default::default() }], None);
    r.reader.limit = Duration::ZERO;
    assert_eq!(read(&r, &with(&["ticket_add", "tickets_read"])).await, Ok(Some("sess_9".into())));
    // The first call was carried out; then the time was over: the next request is the last and has no tool.
    let seen = r.script.seen.lock().unwrap().clone();
    assert_eq!((r.hands.ran.lock().unwrap().len(), seen.len(), seen[1].0.len()), (1, 2, 0));
    assert!(seen[1].2.starts_with("This is the last request"));
    assert!(r.desk.kept.lock().unwrap()[0].ends_with(&format!("ended by: {ENDED_TIME}")));
}
