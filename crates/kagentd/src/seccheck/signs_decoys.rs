//! Decoy paths of a watched server (security-checks.md section 19.8; security work): addresses that nothing links to and no honest
//! visitor asks for. The list is the owner's secret. It lives in a table of its own in `seccheck.sqlite` and is shown on the owner's
//! page only: never in the settings, an export, a ticket, a report, an alert, the audit file, a log or a model request.

use std::collections::BTreeMap;
use std::net::IpAddr;

use rusqlite::params;

use super::settings::{Kind, Target};
use super::signs_event::WebEvent;
use super::signs_judge::{Sign, Timed};
use super::signs_rules::DECOY;
use super::store::Store;
use super::{internal, Refusal, SecCheck};

pub const PER_SERVER: usize = 4;
/// Harmless words somebody looking for hidden things would try.
pub const WORDS: [&str; 8] = ["backup", "old", "export", "private", "staging", "internal", "archive", "dump"];
pub const ENDINGS: [&str; 4] = ["/", ".zip", ".sql", ".bak"];
pub const RANDOM_LEN: usize = 12;
const ALPHABET: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";
/// The plain notice of the nginx lines; `\n` is nginx's own escape.
const NOTICE: &str = "Automated testing of this site is not authorised. Stop.\\n";

/// The decoy paths of one server. Its `Debug` says how many, never which.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Decoys(Vec<String>);

impl std::fmt::Debug for Decoys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Decoys({} paths)", self.0.len())
    }
}

fn path() -> String {
    let word = WORDS[rand::random_range(0..WORDS.len())];
    let random: String = (0..RANDOM_LEN).map(|_| char::from(ALPHABET[rand::random_range(0..ALPHABET.len())])).collect();
    let ending = ENDINGS[rand::random_range(0..ENDINGS.len())];
    format!("/{word}-{random}{ending}")
}

impl Decoys {
    pub fn of(paths: Vec<String>) -> Self {
        Self(paths)
    }

    /// New paths, no two equal. Nothing anybody typed goes into one.
    pub fn generate() -> Self {
        let mut paths: Vec<String> = Vec::with_capacity(PER_SERVER);
        while paths.len() < PER_SERVER {
            let new = path();
            if !paths.contains(&new) {
                paths.push(new);
            }
        }
        Self(paths)
    }

    pub fn paths(&self) -> &[String] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether this is a decoy path, byte for byte as it was asked for: nothing is decoded and the case counts. A decoy that ends in
    /// `/` is also found without that last `/`, and in every path below it: its name is random, so nobody asks there by chance.
    pub fn matches(&self, path: &str) -> bool {
        self.0.iter().any(|d| d == path || d.strip_suffix('/').is_some_and(|short| short == path || path.starts_with(d.as_str())))
    }

    /// The lines for `robots.txt`: fixed words and the paths.
    pub fn robots(&self) -> Vec<String> {
        std::iter::once("User-agent: *".to_string()).chain(self.0.iter().map(|p| format!("Disallow: {p}"))).collect()
    }

    /// The optional nginx lines that answer each path with the notice.
    pub fn nginx(&self) -> Vec<String> {
        self.0.iter().map(|p| format!("location = {p} {{ default_type text/plain; return 403 \"{NOTICE}\"; }}")).collect()
    }
}

/// The rule `srv-decoy-touch`: one sign per source with a new request for a decoy. Behind a proxy the source of the log is the proxy, so
/// there is one sign without a source, and the trusted list cannot apply.
pub fn signs(events: &[Timed<WebEvent>], behind_proxy: bool, trusted: &dyn Fn(IpAddr) -> bool) -> Vec<Sign> {
    let mut per: BTreeMap<Option<IpAddr>, Vec<&Timed<WebEvent>>> = BTreeMap::new();
    for e in events {
        let source = (!behind_proxy).then_some(e.event.source);
        if !source.is_some_and(trusted) {
            per.entry(source).or_default().push(e);
        }
    }
    per.into_iter()
        .filter(|(_, of)| of.iter().any(|e| e.fresh))
        .filter_map(|(source, of)| Some(Sign::new(DECOY, source, of.len(), of.first()?.at, of.last()?.at)))
        .collect()
}

impl Store {
    pub fn decoys(&self, target: &str) -> rusqlite::Result<Decoys> {
        let c = self.conn();
        let mut q = c.prepare("SELECT path FROM decoys WHERE target=?1 ORDER BY rowid")?;
        let paths = q.query_map([target], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(Decoys(paths))
    }

    /// Replaces the server's decoys, all of them or none.
    pub fn set_decoys(&self, target: &str, decoys: &Decoys) -> rusqlite::Result<()> {
        let mut c = self.conn();
        let change = c.transaction()?;
        change.execute("DELETE FROM decoys WHERE target=?1", [target])?;
        for path in &decoys.0 {
            change.execute("INSERT INTO decoys(target, path) VALUES(?1, ?2)", params![target, path])?;
        }
        change.commit()
    }

    /// Removes the decoys of every server that is not in `keep`.
    pub fn decoys_keep_only(&self, keep: &[&str]) -> rusqlite::Result<()> {
        let held: Vec<String> = {
            let c = self.conn();
            let mut q = c.prepare("SELECT DISTINCT target FROM decoys")?;
            let rows = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            rows
        };
        for target in held.iter().filter(|t| !keep.contains(&t.as_str())) {
            self.set_decoys(target, &Decoys::default())?;
        }
        Ok(())
    }
}

impl SecCheck {
    /// The owner's click: new decoys for a server whose signs are switched on, in place of the old ones.
    pub fn make_decoys(&self, id: &str) -> Result<Target, Refusal> {
        let target = self.target(id)?;
        if target.kind != Kind::Server {
            return Err(Refusal::new("wrong_kind", "decoy paths are for a server"));
        }
        if self.config().signs.server(id).is_none() {
            return Err(Refusal::new("off", "switch on the watching of this server's logs first"));
        }
        self.store.set_decoys(id, &Decoys::generate()).map_err(internal)?;
        Ok(target)
    }

    pub fn remove_decoys(&self, id: &str) -> Result<(), Refusal> {
        self.target(id)?;
        self.store.set_decoys(id, &Decoys::default()).map_err(internal)
    }
}
