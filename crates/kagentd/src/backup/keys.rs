//! The keys of a backup (backup.md section 5.1): what is asked at the terminal, the entries of the desktop keyring that go in, and putting them
//! back one by one.

use std::fs::File;

use kagent_core::platform::hidden_input;

use super::locked::{gpg, Lock, Passphrase, SHORTEST};
use super::snapshot::Stop;
use crate::secrets::all::{self, Kept};

/// The entry of a backup that holds the keyring's part.
pub const FILE: &str = "keys.json";

/// The one who answers, and the keyring: the real ones, or a test's.
pub trait Owner {
    fn hidden(&mut self, prompt: &str) -> Result<Passphrase, String>;
    fn yes(&mut self, question: &str) -> Result<bool, String>;
}

pub trait Ring {
    /// `None`: there is no keyring here.
    fn all(&mut self) -> Result<Option<Vec<Kept>>, String>;
    /// The kind and id of every entry and no value; `None`: there is no keyring here.
    fn names(&mut self) -> Result<Option<Vec<(String, String)>>, String>;
    fn now(&mut self, k: &Kept) -> Result<Option<String>, String>;
    fn keep(&mut self, k: &Kept) -> Result<(), String>;
}

pub struct Terminal<'a> {
    tty: File,
    stop: &'a Stop<'a>,
}

impl<'a> Terminal<'a> {
    pub fn open(stop: &'a Stop<'a>) -> Result<Self, String> {
        let tty = hidden_input::terminal().map_err(|_| "the passphrase is typed at a terminal, and there is none here".to_string())?;
        Ok(Self { tty, stop })
    }

    fn ask(&self, prompt: &str, hidden: bool) -> Result<String, String> {
        hidden_input::ask(&self.tty, prompt, hidden, &|| self.stop.check().is_err()).map_err(|e| e.to_string())
    }
}

impl Owner for Terminal<'_> {
    fn hidden(&mut self, prompt: &str) -> Result<Passphrase, String> {
        self.ask(prompt, true).map(Passphrase::new)
    }
    fn yes(&mut self, question: &str) -> Result<bool, String> {
        self.ask(&format!("{question} [y/N] "), false).map(|a| matches!(a.trim(), "y" | "Y" | "yes"))
    }
}

/// The keyring of the login. An instance under `KAGENT_HOME` has none.
pub struct Desktop;

/// How long one call of the keyring may take: it can wait for the owner to unlock it, and it can hang.
const RING_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

impl Desktop {
    fn run<T>(work: impl std::future::Future<Output = anyhow::Result<T>>) -> Result<T, String> {
        Self::run_within(RING_WAIT, work)
    }

    /// `work` to its end, or an error after `wait`: a keyring that connected and then says nothing does not hold the command for ever.
    pub(super) fn run_within<T>(wait: std::time::Duration, work: impl std::future::Future<Output = anyhow::Result<T>>) -> Result<T, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        match rt.block_on(async { tokio::time::timeout(wait, work).await }) {
            Ok(done) => done.map_err(|e| format!("the desktop keyring: {e:#}")),
            Err(_) => Err(format!("the desktop keyring gave no answer in {} seconds (is it waiting to be unlocked?)", wait.as_secs())),
        }
    }
}

impl Ring for Desktop {
    fn all(&mut self) -> Result<Option<Vec<Kept>>, String> {
        if all::uses_keyring() { Self::run(all::all()) } else { Ok(None) }
    }
    fn names(&mut self) -> Result<Option<Vec<(String, String)>>, String> {
        if all::uses_keyring() { Self::run(all::names()) } else { Ok(None) }
    }
    fn now(&mut self, k: &Kept) -> Result<Option<String>, String> {
        Self::run(all::now(k))
    }
    fn keep(&mut self, k: &Kept) -> Result<(), String> {
        Self::run(all::keep(k))
    }
}

/// A new passphrase, typed twice.
pub fn new_lock(owner: &mut dyn Owner) -> Result<Lock, String> {
    let program = gpg()?;
    let pass = owner.hidden(&format!("This backup will hold your keys, encrypted with a passphrase of at least {SHORTEST} characters.\nKAgent does not keep it: without it nobody can open the backup.\nPassphrase: "))?;
    if !pass.long_enough() {
        return Err(format!("the passphrase has fewer than {SHORTEST} characters"));
    }
    if !pass.same(&owner.hidden("The same again: ")?) {
        return Err("the two passphrases are not the same".into());
    }
    Lock::new(program, pass)
}

/// The passphrase of a backup that is there.
pub fn known_lock(owner: &mut dyn Owner) -> Result<Lock, String> {
    Lock::new(gpg()?, owner.hidden("Passphrase of the backup: ")?)
}

/// What became of the keys of a restored backup.
#[derive(Default, Debug, PartialEq)]
pub struct Returned {
    pub put: Vec<String>,
    pub left: Vec<String>,
    pub same: usize,
    pub failed: Vec<String>,
    /// There is no keyring for this KAgent.
    pub nowhere: bool,
}

/// Offer each key for the keyring, by its name. It is the one keyring of the login, so a KAgent that runs now uses what is put there.
pub fn offer(keys: &[Kept], ring: &mut dyn Ring, owner: &mut dyn Owner) -> Returned {
    let mut out = Returned::default();
    // A look at the keyring first: none here is said once, not per key.
    if !matches!(ring.all(), Ok(Some(_))) {
        out.nowhere = !keys.is_empty();
        out.left = keys.iter().map(name).collect();
        return out;
    }
    for k in keys {
        let question = match ring.now(k) {
            Ok(Some(v)) if v == k.value => {
                out.same += 1;
                continue;
            }
            Ok(Some(_)) => format!("{}: the desktop keyring has another one now. Replace it with the one of the backup?", name(k)),
            Ok(None) => format!("{}: put it into the desktop keyring?", name(k)),
            Err(e) => {
                out.failed.push(format!("{}: {e}", name(k)));
                continue;
            }
        };
        match owner.yes(&question) {
            Ok(true) => match ring.keep(k) {
                Ok(()) => out.put.push(name(k)),
                Err(e) => out.failed.push(format!("{}: {e}", name(k))),
            },
            _ => out.left.push(name(k)),
        }
    }
    out
}

/// The kind and the id, never the value; from an untrusted file, so without what a terminal would act on.
fn name(k: &Kept) -> String {
    named(&k.kind, &k.id)
}

/// How an entry of the keyring is called in a report and in a backup's list.
pub fn named(kind: &str, id: &str) -> String {
    super::report::plain(&format!("{kind} key \"{id}\""))
}
