//! The watches that run (mail-watch.md section 3): one connection per watch that is on, none when no watch is on. A failure waits
//! longer each time; a password the server refuses three times stops the watch until the owner saves it again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::TcpStream;
use tokio::time::{sleep, Instant};
use tokio_rustls::client::TlsStream;

use super::claim::{Receipt, Receipts};
use super::imap::{Client, Error, Mailbox};
use super::log::Log;
use super::look::{look, Reader, Shelf};
use super::state::{mark, Seen, States};
use super::store::WatchStore;
use super::wire::Dial;
use super::Watch;
use crate::secrets::TokenStore;
use crate::triggers::seal::Seal;

/// The waits after a failure, in minutes; the last one repeats.
const WAITS: [u64; 5] = [1, 2, 5, 15, 30];
/// The longest wait for the server's word of new mail before it is asked again.
const IDLE_MOST: Duration = Duration::from_secs(25 * 60);
/// After this many refused logins in a row the watch stops.
pub const REFUSALS: u32 = 3;

pub const NO_PASSWORD: &str = "no password is stored for this mailbox";
pub const NO_READER: &str = "this version of KAgent cannot read a message yet";

/// Where the password of a watch's mailbox comes from.
#[async_trait]
pub trait Passwords: Send + Sync {
    async fn get(&self, watch: &str) -> Option<String>;
}

/// The password files `<config>/mail-watch-<id>.secret` (0600). The keyring comes with the route that stores a password.
pub struct FilePasswords(pub PathBuf);

#[async_trait]
impl Passwords for FilePasswords {
    async fn get(&self, watch: &str) -> Option<String> {
        // `TokenStore::get` also tells the redactor of the value.
        TokenStore::File(self.0.join(format!("mail-watch-{watch}.secret"))).get().await.ok().flatten()
    }
}

/// The reader of this part: there is none, so a claimed message is recorded as failed and never read by itself.
pub struct NoReader;

#[async_trait]
impl Reader for NoReader {
    async fn read(&self, _watch: &Watch, _sender: &str, _receipt: &Receipt) -> Result<Option<String>, &'static str> {
        Err(NO_READER)
    }
}

/// An open, logged-in connection with the mailbox opened read-only.
pub struct Open<S> {
    pub client: Client<S>,
    pub mailbox: Mailbox,
    pub idle: bool,
}

fn seen_or_new(states: &States, watch: &Watch) -> Seen {
    states.get(&watch.id).unwrap_or_else(|| Seen { account: mark(&watch.account), ..Seen::default() })
}

/// Connect, log in and open the mailbox. A refused login is counted; a login that works ends the count.
pub async fn open(watch: &Watch, dial: &Dial, passwords: &dyn Passwords, states: &States) -> Result<Open<TlsStream<TcpStream>>, Error> {
    let password = passwords.get(&watch.id).await.ok_or(NO_PASSWORD)?;
    let mut client = Client::greet(dial.connect(&watch.account).await?).await?;
    let logged_in = client.login(&watch.account.user, &password).await;
    drop(password);
    let mut seen = seen_or_new(states, watch);
    let refused = match &logged_in {
        Err(Error::Refused) => seen.refused.saturating_add(1),
        _ => 0,
    };
    if refused != seen.refused {
        seen.refused = refused;
        if let Err(e) = states.save(&watch.id, &seen) {
            tracing::warn!(watch = %watch.id, "the count of refused logins could not be stored: {e}");
        }
    }
    logged_in?;
    let idle = client.can_idle().await?;
    let mailbox = client.examine(&watch.account.mailbox).await?;
    Ok(Open { client, mailbox, idle })
}

/// Follow one mailbox until the connection fails.
async fn session(watch: &Watch, dial: &Dial, passwords: &dyn Passwords, shelf: &Shelf) -> Result<(), Error> {
    let Open { mut client, mailbox, idle } = open(watch, dial, passwords, &shelf.states).await?;
    let poll = Duration::from_secs(watch.account.poll_seconds.into());
    loop {
        look(&mut client, watch, mailbox, shelf).await?;
        if idle {
            // The server's word can be lost: a look comes at the latest after six polls.
            client.idle(IDLE_MOST.min(poll * 6)).await?;
        } else {
            sleep(poll).await;
            client.noop().await?;
        }
    }
}

/// Follow one mailbox for as long as the daemon runs, or until the server refused the password three times.
async fn follow(watch: Watch, dial: Dial, passwords: Arc<dyn Passwords>, shelf: Arc<Shelf>) {
    let (mut failures, mut said): (usize, Option<(String, Instant)>) = (0, None);
    loop {
        if seen_or_new(&shelf.states, &watch).refused >= REFUSALS {
            tracing::warn!(watch = %watch.id, "the mail server refuses the password: the watch stops until the password is saved again");
            return;
        }
        let began = Instant::now();
        let why = match session(&watch, &dial, passwords.as_ref(), &shelf).await {
            Ok(()) => continue,
            Err(Error::Refused) => "the server refused the user name and password".to_string(),
            Err(Error::Failed(why)) => why,
        };
        // A connection that held for a while was not a failure of this kind: the waits start again.
        failures = if began.elapsed() > Duration::from_secs(600) { 0 } else { failures + 1 };
        if said.as_ref().is_none_or(|(last, at)| *last != why || at.elapsed() > Duration::from_secs(3600)) {
            tracing::warn!(watch = %watch.id, "the mailbox is not watched for now: {why}");
            said = Some((why, Instant::now()));
        }
        sleep(Duration::from_secs(60 * WAITS[failures.min(WAITS.len()) - 1])).await;
    }
}

/// Start the watches that are on; how many. No watch on: nothing is spawned and nothing connects.
pub fn start(config: &Path, data: &Path, seal: Seal) -> usize {
    let store = WatchStore::load(config.join("mail-watch.json"), &seal);
    let on = store.on();
    if on.is_empty() {
        return 0;
    }
    let data = data.join("mail-watch");
    let receipts = Receipts::new(data.join("receipts"), seal);
    let now: Arc<dyn Fn() -> chrono::DateTime<chrono::Local> + Send + Sync> = Arc::new(chrono::Local::now);
    let removed = receipts.trim(now());
    if removed > 0 {
        tracing::info!("{removed} old receipts of the mailbox watches were removed");
    }
    let shelf = Arc::new(Shelf { receipts, log: Log::new(data.join("decisions")), states: States::new(data.join("state")), now, reader: Arc::new(NoReader) });
    let passwords: Arc<dyn Passwords> = Arc::new(FilePasswords(config.to_path_buf()));
    for watch in &on {
        tokio::spawn(follow(watch.clone(), Dial::default(), passwords.clone(), shelf.clone()));
    }
    on.len()
}
