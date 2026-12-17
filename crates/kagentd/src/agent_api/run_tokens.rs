//! Run tokens (agent-integration.md section 2.1, coders.md section 14.3): the token of ONE research run of Claude Code. Minted by the daemon
//! when the run's process is about to start, kept in memory only (its SHA-256), never in `agent-tokens.json`, never listed, never shown;
//! dropped the moment its run ends or is stopped, and forgotten by a restart. Security work: the door accepts it only while its run is live.

use std::sync::Mutex;

use chrono::{DateTime, Utc};

use super::tokens::{TokenAllow, TokenView};
use crate::capture::keys::hash_of;
use crate::server::token_eq;

/// The name of a run's token, as the audit log and the recent list show it.
pub fn name_of(run: &str) -> String {
    format!("research {run}")
}

struct Live {
    id: String,
    run: String,
    hash: String,
    created_at: DateTime<Utc>,
}

impl Live {
    fn view(&self) -> TokenView {
        TokenView { id: self.id.clone(), name: name_of(&self.run), created_at: self.created_at, expires_at: None, last_used_at: None, allow: TokenAllow::default(), run: Some(self.run.clone()) }
    }
}

/// The run tokens of this daemon, in memory.
#[derive(Default)]
pub struct RunTokens {
    live: Mutex<Vec<Live>>,
}

fn random_hex(n: usize) -> String {
    use rand::RngCore;
    let mut bytes = vec![0u8; n];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl RunTokens {
    /// A new token for `run`: the token itself, which is in no other place than this answer. A run that had one gets a new one (the old
    /// one is dead at once).
    pub fn mint(&self, run: &str) -> String {
        let token = format!("at_{}", random_hex(32));
        let mut live = self.live.lock().unwrap();
        live.retain(|l| l.run != run);
        live.push(Live { id: format!("r_{}", random_hex(4)), run: run.to_string(), hash: hash_of(&token), created_at: Utc::now() });
        token
    }

    /// The run ended, was stopped or timed out: its token is dead from now on. Whether it had one.
    pub fn revoke(&self, run: &str) -> bool {
        let mut live = self.live.lock().unwrap();
        let before = live.len();
        live.retain(|l| l.run != run);
        live.len() != before
    }

    /// The run token a bearer value is, or `None`. Every hash is compared, in constant time each.
    pub fn authenticate(&self, presented: &str) -> Option<TokenView> {
        let hash = hash_of(presented);
        let live = self.live.lock().unwrap();
        let mut found = None;
        for l in live.iter() {
            if token_eq(&l.hash, &hash) {
                found = Some(l.view());
            }
        }
        found
    }

    /// How many runs hold a token now (tests, the log).
    pub fn count(&self) -> usize {
        self.live.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_token_lives_as_long_as_its_run_and_is_bound_to_it() {
        let t = RunTokens::default();
        let a = t.mint("run-a");
        let b = t.mint("run-b");
        assert!(a.starts_with("at_") && a.len() == 67 && a != b);
        let view = t.authenticate(&a).unwrap();
        assert_eq!((view.run.as_deref(), view.name.as_str()), (Some("run-a"), "research run-a"));
        assert!(view.id.starts_with("r_"));
        assert!(t.revoke("run-a") && !t.revoke("run-a"));
        assert!(t.authenticate(&a).is_none(), "dead after the end of its run");
        assert_eq!(t.authenticate(&b).unwrap().run.as_deref(), Some("run-b"), "another run's token is its own");
        assert!(t.authenticate("at_0000000000000000000000000000000000000000000000000000000000000000").is_none(), "guessed");
        assert!(t.authenticate("").is_none());
        let again = t.mint("run-b");
        assert!(t.authenticate(&b).is_none() && t.authenticate(&again).is_some(), "a second mint kills the first");
        assert!(RunTokens::default().authenticate(&again).is_none(), "a new daemon knows none");
        assert_eq!(t.count(), 1);
    }
}
