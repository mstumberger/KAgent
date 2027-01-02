//! The watches that run (mail-watch.md section 3): one connection per watch that is on, none when no watch is on. A failure waits
//! longer each time; a password the server refuses three times stops the watch until the owner saves it again.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::TcpStream;
use tokio::time::{sleep, Instant};
use tokio_rustls::client::TlsStream;

use super::imap::{Client, Error, Mailbox};
use super::look::{look, Shelf};
use super::state::{mark, Seen, States};
use super::wire::Dial;
use super::Watch;
use crate::secrets::TokenStore;

/// The waits after a failure, in minutes; the last one repeats.
const WAITS: [u64; 5] = [1, 2, 5, 15, 30];
/// The longest wait for the server's word of new mail before it is asked again.
const IDLE_MOST: Duration = Duration::from_secs(25 * 60);
/// After this many refused logins in a row the watch stops.
pub const REFUSALS: u32 = 3;

pub const NO_PASSWORD: &str = "no password is stored for this mailbox";
/// What the keyring and the redactor call the password.
const LABEL: &str = "KAgent mailbox password";

/// Where the password of a watch's mailbox comes from. A password belongs to the login it was saved for (`Account::login`).
#[async_trait]
pub trait Passwords: Send + Sync {
    /// The password that was saved for the login of this watch's account; none when it was saved for another.
    async fn get(&self, watch: &Watch) -> Option<String>;
    /// Keep the password for the login of this watch's account. A store that only reads keeps none.
    async fn set(&self, _watch: &Watch, _password: &str) -> anyhow::Result<()> {
        anyhow::bail!("this store keeps no password")
    }
    async fn clear(&self, _watch: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// The passwords of the watches: the keyring item `kind=mail-watch, id=<watch>`, or the file `<config>/mail-watch-<id>.secret` (0600)
/// where a daemon keeps its secrets in files (`TokenStore::named`). The secret is the login in the first line, then the password.
pub struct KeptPasswords {
    pub config: PathBuf,
    /// Never the keyring, whatever the environment says.
    pub files_only: bool,
}

impl KeptPasswords {
    /// Beside the config: where a password of this watch was kept, from the moment one is kept (or found) until it is cleared:
    /// `file`, `keyring`, or `both` (one in the keyring, a later one in the file while no keyring answered). Named as a secret's
    /// file, so a backup takes it with the keys and only with them.
    fn kept_mark(&self, watch: &str) -> PathBuf {
        self.config.join(format!("mail-watch-{watch}-kept.secret"))
    }

    fn file(&self, watch: &str) -> PathBuf {
        self.config.join(format!("mail-watch-{watch}.secret"))
    }

    /// Write where the password is now, after it was kept or found.
    fn mark(&self, watch: &str, before: Option<&str>) -> std::io::Result<()> {
        let now = match (before, self.file(watch).exists()) {
            (Some("keyring" | "both"), true) => "both",
            (_, true) => "file",
            (_, false) => "keyring",
        };
        std::fs::write(self.kept_mark(watch), now)
    }

    /// The end of a clear. Forgiven is one thing only: no keyring answers, and a password of this watch was never kept anywhere
    /// but in the file (which the store has removed), so the keyring holds nothing of it. A keyring that refused the delete, a
    /// file that could not be removed, and a silent keyring that may hold the password are failures: the watch is not deleted
    /// over them.
    pub(super) fn cleared(&self, watch: &str, store: anyhow::Result<()>) -> anyhow::Result<()> {
        let mark = self.kept_mark(watch);
        let gone = |r: std::io::Result<()>| match r {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(anyhow::Error::from(e)),
            _ => Ok(()),
        };
        match store {
            Ok(()) => gone(std::fs::remove_file(&mark)),
            Err(e) => match (e.downcast_ref::<crate::secrets::KeyringSilent>(), std::fs::read_to_string(&mark).ok().as_deref()) {
                (Some(_), None | Some("file")) => gone(std::fs::remove_file(&mark)),
                _ => Err(e),
            },
        }
    }

    fn store(&self, watch: &str) -> TokenStore {
        let file = format!("mail-watch-{watch}.secret");
        match self.files_only {
            true => TokenStore::File(self.config.join(file)),
            false => TokenStore::named(&self.config, "mail-watch", LABEL, watch, &file),
        }
    }
}

#[async_trait]
impl Passwords for KeptPasswords {
    async fn get(&self, watch: &Watch) -> Option<String> {
        let kept = self.store(&watch.id).get().await.ok().flatten()?;
        // A password from before the mark existed, or one whose mark a restore without keys left out: found, so marked.
        if !self.kept_mark(&watch.id).exists() {
            if let Err(e) = self.mark(&watch.id, None) {
                tracing::warn!("the mark of a mailbox watch's password could not be written: {e}");
            }
        }
        let (login, password) = kept.split_once('\n')?;
        kagent_core::redact::note_raw(LABEL, password);
        (login == watch.account.login()).then(|| password.to_string())
    }

    async fn set(&self, watch: &Watch, password: &str) -> anyhow::Result<()> {
        // The store tells the redactor of the record; the password is told apart, whatever characters it has.
        kagent_core::redact::note_raw(LABEL, password);
        // The mark first, as the strict one: a password that is kept without its mark could be left behind by a clear.
        let before = std::fs::read_to_string(self.kept_mark(&watch.id)).ok();
        if before.is_none() {
            std::fs::write(self.kept_mark(&watch.id), "keyring")?;
        }
        self.store(&watch.id).set(&format!("{}\n{password}", watch.account.login())).await?;
        Ok(self.mark(&watch.id, before.as_deref())?)
    }

    /// A keyring that does not answer is an error: the password may still be in it, and the watch is not deleted over it.
    async fn clear(&self, watch: &str) -> anyhow::Result<()> {
        self.cleared(watch, self.store(watch).clear_surely().await)
    }
}

/// An open, logged-in connection with the mailbox opened read-only.
pub struct Open<S> {
    pub client: Client<S>,
    pub mailbox: Mailbox,
    pub idle: bool,
}

pub fn seen_or_new(states: &States, watch: &Watch) -> Seen {
    states.get(&watch.id).unwrap_or_else(|| Seen { account: mark(&watch.account), ..Seen::default() })
}

/// Connect, log in and open the mailbox. A refused login is counted; a login that works ends the count.
pub async fn open(watch: &Watch, dial: &Dial, passwords: &dyn Passwords, states: &States) -> Result<Open<TlsStream<TcpStream>>, Error> {
    let password = passwords.get(watch).await.ok_or(NO_PASSWORD)?;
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

/// How long the watch waits after this many failures in a row (1 and more): 1, 2, 5, 15 minutes, then 30 for every further one.
pub fn wait_after(failures: usize) -> Duration {
    Duration::from_secs(60 * WAITS[failures.clamp(1, WAITS.len()) - 1])
}

/// Follow one mailbox for as long as the daemon runs, or until the server refused the password three times.
pub async fn follow(watch: Watch, dial: Dial, passwords: Arc<dyn Passwords>, shelf: Arc<Shelf>) {
    let (mut failures, mut said): (usize, Option<(String, Instant)>) = (0, None);
    loop {
        if seen_or_new(&shelf.states, &watch).refused >= REFUSALS {
            tracing::warn!(watch = %watch.id, "the mail server refuses the password: the watch stops until the password is saved again");
            // An open page shows the warning now, not at its next load.
            shelf.reading.changed();
            return;
        }
        let began = Instant::now();
        let why = match session(&watch, &dial, passwords.as_ref(), &shelf).await {
            Ok(()) => continue,
            // The third refusal stops the watch at once, not after the wait below.
            Err(Error::Refused) if seen_or_new(&shelf.states, &watch).refused >= REFUSALS => continue,
            Err(Error::Refused) => "the server refused the user name and password".to_string(),
            Err(Error::Failed(why)) => why,
        };
        // A connection that held for a while was not a failure of this kind: the waits start again.
        failures = if began.elapsed() > Duration::from_secs(600) { 0 } else { failures + 1 };
        if said.as_ref().is_none_or(|(last, at)| *last != why || at.elapsed() > Duration::from_secs(3600)) {
            tracing::warn!(watch = %watch.id, "the mailbox is not watched for now: {why}");
            said = Some((why, Instant::now()));
        }
        sleep(wait_after(failures)).await;
    }
}
