//! A paired phone behind a request of the security checks (security-checks.md section 22; security work): what an answer may show it. The
//! door (`remote/door.rs`) decides which route needs a Step-up; this looks at the same fact again before a secret is written into an answer.

use kagent_core::audit::remote;
use serde_json::{json, Map, Value};

use super::settings::{Kind, Target};
use super::{internal, Refusal, SecCheck};

/// Whether an answer that is about a secret may hold it: for the machine itself, and for a phone whose request came with a Step-up.
pub fn may_see_secrets() -> bool {
    !remote::unsigned()
}

/// Whether the owner's own window (or nobody at all) is behind this: every other answer holds no secret, with a Step-up too.
pub fn at_the_machine() -> bool {
    remote::current().is_none()
}

impl SecCheck {
    /// What is secret about a target (P1): the proof token of a site or a server, and the decoy paths of a watched server.
    fn secrets(&self, t: &Target) -> Result<Map<String, Value>, Refusal> {
        let mut held = Map::new();
        if t.kind != Kind::Repo {
            held.insert("token".into(), json!(self.store.proof(t).map_err(internal)?.token));
        }
        if t.kind == Kind::Server && self.config().signs.server(&t.id).is_some() {
            let decoys = self.store.decoys(&t.id).map_err(internal)?;
            if !decoys.is_empty() {
                held.insert("decoys".into(), json!({"paths": decoys.paths(), "robots": decoys.robots(), "nginx": decoys.nginx()}));
            }
        }
        Ok(held)
    }

    /// The secrets of a target, or only the names of what is left out (P2).
    pub(super) fn secret_part(&self, t: &Target, show: bool) -> Result<Map<String, Value>, Refusal> {
        let held = self.secrets(t)?;
        if show || held.is_empty() {
            return Ok(held);
        }
        Ok(Map::from_iter([("withheld".to_string(), json!(held.keys().collect::<Vec<_>>()))]))
    }
}
