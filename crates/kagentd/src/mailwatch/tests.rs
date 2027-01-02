//! The tests of the mailbox watch (mail-watch.md section 13): a mail server of the tests' own, a reader that is given, a clock that is
//! given, temporary folders. No network beyond this machine, no root, no key.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Local, TimeZone};

use super::claim::Receipts;
use super::log::Log;
use super::look::{Incoming, Reader, Shelf};
use super::reading::Reading;
use super::state::States;
use super::store::{bare, KIND};
use super::{Account, Auth, Deliver, Sender, Watch, WatchPolicy};
use crate::triggers::seal::Seal;

mod gate;
mod limits;
mod live;
mod login;
mod look;
mod open;
mod reader;
mod reading;
mod tools;
mod tools_loop;
mod rig;
mod service;
mod store;
mod switch;
mod switch_baseline;
mod switch_race;

pub const HOST: &str = "imap.example.com";
pub const SERVER: &str = "mx.example.com";
pub const FRIEND: &str = "billing@example.org";
pub const PASSWORD: &str = "correct horse battery staple 7719";

fn seal() -> Seal {
    Seal::new(Some(b"the key of the tests".to_vec()))
}

fn at(day: u32, hour: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(2027, 1, day, hour, 0, 0).unwrap()
}

/// A watch that is on, with a model, as the owner's route would save it.
fn watch() -> Watch {
    let w = Watch {
        id: "mw_0000abcd".into(),
        name: "invoices".into(),
        enabled: true,
        account: Account { host: HOST.into(), port: 993, user: "me@example.com".into(), mailbox: "INBOX".into(), poll_seconds: 300 },
        senders: vec![Sender { address: FRIEND.into(), tools: vec!["ticket_add".into()] }],
        auth: Auth { server: SERVER.into() },
        what: "Say who wants what.".into(),
        model: Some("local::small".into()),
        deliver: vec![Deliver::Session],
        max_bytes: 20_000,
        policy: WatchPolicy::default(),
        mac: String::new(),
        problem: None,
    };
    signed(w)
}

fn signed(w: Watch) -> Watch {
    let mac = seal().of(KIND, &w.id, &bare(&w)).unwrap();
    Watch { mac, ..w }
}

/// A reader that is given: it records what it was asked to read and answers as told.
#[derive(Default)]
struct FakeReader {
    asked: Mutex<Vec<(String, String)>>,
    /// The whole of each message it was given.
    given: Mutex<Vec<Vec<u8>>>,
    fails: bool,
}

#[async_trait]
impl Reader for FakeReader {
    async fn read(&self, _watch: &Watch, mail: &Incoming<'_>) -> Result<Option<String>, &'static str> {
        self.asked.lock().unwrap().push((mail.sender.to_string(), mail.key.to_string()));
        self.given.lock().unwrap().push(mail.raw.to_vec());
        match self.fails {
            true => Err("the model gave no answer"),
            false => Ok(Some("sess_1".into())),
        }
    }
}

struct Bench {
    dir: tempfile::TempDir,
    shelf: Shelf,
    reader: Arc<FakeReader>,
    clock: Arc<Mutex<DateTime<Local>>>,
    events: tokio::sync::broadcast::Sender<kagent_core::protocol::AgentEvent>,
}

fn bench_with(reader: FakeReader) -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("mail-watch");
    let reader = Arc::new(reader);
    let clock = Arc::new(Mutex::new(at(1, 12)));
    let now = clock.clone();
    let events = tokio::sync::broadcast::channel(64).0;
    let shelf = Shelf { receipts: Receipts::new(data.join("receipts"), seal()), log: Log::new(data.join("decisions")), states: States::new(data.join("state")), now: Arc::new(move || *now.lock().unwrap()), reader: reader.clone(), reading: Reading::new(events.clone()) };
    Bench { dir, shelf, reader, clock, events }
}

fn bench() -> Bench {
    bench_with(FakeReader::default())
}

/// Every file under a folder as one text: what a sweep for a secret or a stranger's words reads.
fn all_text(dir: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        match path.is_dir() {
            true => text.push_str(&all_text(&path)),
            false => text.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default())),
        }
    }
    text
}
