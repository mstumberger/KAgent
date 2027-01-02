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
    /// A watch was made: nothing of it is kept anywhere yet.
    fn begin(&self, _watch: &str) -> std::io::Result<()> {
        Ok(())
    }
    /// A watch is gone: what the store noted of it beside the password goes too.
    fn forget(&self, _watch: &str) {}
}

/// The passwords of the watches: the keyring item `kind=mail-watch, id=<watch>`, or the file `<config>/mail-watch-<id>.secret` (0600)
/// where a daemon keeps its secrets in files (`TokenStore::named`). The secret is the login in the first line, then the password.
pub struct KeptPasswords {
    pub config: PathBuf,
    /// Never the keyring, whatever the environment says.
    pub files_only: bool,
}

impl KeptPasswords {
    /// Beside the config: where a password of this watch may be. `none` from the moment the watch is made, `file` once one was
    /// kept by a store that cannot reach the keyring, `both` once a store that may reach the keyring was asked to keep one. It
    /// only goes up; a clear that is sure sets it back to `none`. Named as a secret's file, so a backup takes it with the keys
    /// and only with them.
    fn kept_mark(&self, watch: &str) -> PathBuf {
        self.config.join(format!("mail-watch-{watch}-kept.secret"))
    }

    /// Whole or not at all: a stop in the middle must not leave an empty mark.
    fn write_mark(&self, watch: &str, mark: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.config)?;
        kagent_core::atomic::write_with(&self.kept_mark(watch), mark.as_bytes(), kagent_core::atomic::Options { mode: Some(0o600), sync: true })
    }

    /// The end of a clear. Forgiven is one thing only: no keyring answers, and the mark reads exactly `none` or `file`, so no
    /// store that may reach the keyring was ever asked to keep a password of this watch. A mark that is missing (a watch from
    /// before the mark, a restore without keys), that cannot be read, is empty or says anything else is not forgiven, and
    /// neither is a keyring that refused the delete or a file that could not be removed: the watch is not deleted over them.
    pub(super) fn cleared(&self, watch: &str, store: anyhow::Result<()>) -> anyhow::Result<()> {
        if let Err(e) = store {
            let only_file = matches!(std::fs::read_to_string(self.kept_mark(watch)).as_deref(), Ok("none" | "file"));
            if !(only_file && e.downcast_ref::<crate::secrets::KeyringSilent>().is_some()) {
                return Err(e);
            }
        }
        Ok(self.write_mark(watch, "none")?)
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
        let (login, password) = kept.split_once('\n')?;
        kagent_core::redact::note_raw(LABEL, password);
        (login == watch.account.login()).then(|| password.to_string())
    }

    async fn set(&self, watch: &Watch, password: &str) -> anyhow::Result<()> {
        // The store tells the redactor of the record; the password is told apart, whatever characters it has.
        kagent_core::redact::note_raw(LABEL, password);
        // The mark first, and raised before the store is asked: a stop, a dropped request or an error after the keyring took
        // the password leaves the mark at least as strict as what is kept.
        let store = self.store(&watch.id);
        let now = std::fs::read_to_string(self.kept_mark(&watch.id));
        let raised = raised(now.as_deref().ok(), !matches!(store, TokenStore::File(_)));
        if now.as_deref().ok() != Some(raised) {
            self.write_mark(&watch.id, raised)?;
        }
        store.set(&format!("{}\n{password}", watch.account.login())).await
    }

    fn begin(&self, watch: &str) -> std::io::Result<()> {
        self.write_mark(watch, "none")
    }

    fn forget(&self, watch: &str) {
        let _ = std::fs::remove_file(self.kept_mark(watch));
    }

    /// A keyring that does not answer is an error: the password may still be in it, and the watch is not deleted over it.
    async fn clear(&self, watch: &str) -> anyhow::Result<()> {
        self.cleared(watch, self.store(watch).clear_surely().await)
    }
}

/// The mark before a password is kept: `file` only when it read exactly `none` or `file` and the store cannot reach the keyring;
/// in every other case `both` (a missing, empty or unknown mark is never lowered).
pub(super) fn raised(now: Option<&str>, reaches_keyring: bool) -> &'static str {
    match (now, reaches_keyring) {
        (Some("none" | "file"), false) => "file",
        _ => "both",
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
