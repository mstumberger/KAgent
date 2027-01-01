//! A paired phone behind a request of the security checks (security-checks.md section 22; security work): what an answer may show it. The
//! door (`remote/door.rs`) decides which route needs a Step-up; this looks at the same fact again before a secret is written into an answer.
//! And what the audit record of a change says: written first, with ids and fixed words only.

use std::time::Duration;

use kagent_core::audit::remote;
use serde_json::{json, Map, Value};

use super::findings::Finding;
use super::settings::{Kind, SeccheckSection, Target, KEY};
use super::{checks, internal, selftest, Refusal, SecCheck};

/// The most a self test from a route may take.
const SELFTEST_LIMIT: Duration = Duration::from_secs(120);

/// Who the audit records name: the owner at the machine, or the Paired device (whose name the record holds in `remote`).
pub fn who() -> String {
    remote::current().map_or_else(|| "owner".to_string(), |by| format!("phone:{}", by.device))
}

/// Whether an answer that is about a secret may hold it: for the machine itself, and for a phone whose request came with a Step-up.
pub fn may_see_secrets() -> bool {
    !remote::unsigned()
}

/// Whether the owner's own window (or nobody at all) is behind this: every other answer holds no secret, with a Step-up too.
pub fn at_the_machine() -> bool {
    remote::current().is_none()
}

/// The words of a finding that a model or the owner wrote. Everything else of a finding is the daemon's own or a place.
const WORDS: [&str; 2] = ["acceptedReason", "claim"];

/// A finding in an answer. Not at the machine it goes without the words, and `withheld` names those there are (P2).
pub(super) fn finding_view(f: &Finding) -> Result<Value, Refusal> {
    let mut v = serde_json::to_value(f).map_err(internal)?;
    if !at_the_machine() {
        let held: Vec<&str> = v.as_object_mut().map(|f| WORDS.into_iter().filter(|w| f.remove(*w).is_some()).collect()).unwrap_or_default();
        if !held.is_empty() {
            v["withheld"] = json!(held);
        }
    }
    Ok(v)
}

/// Those words alone, or without a Step-up of a phone only their names.
pub fn words(f: &Finding) -> Value {
    let words: Map<String, Value> = [("acceptedReason", &f.accepted_reason), ("claim", &f.claim)].into_iter().filter_map(|(key, w)| Some((key.to_string(), json!(w.as_ref()?)))).collect();
    let mut v = json!({"id": f.id});
    if may_see_secrets() {
        words.into_iter().for_each(|(key, word)| v[key] = word);
    } else if !words.is_empty() {
        v["withheld"] = json!(words.keys().collect::<Vec<_>>());
    }
    v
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

    /// Records `data` before what it is about (P5). When it cannot be written a phone is refused; the window's own change goes on.
    pub fn record_change(&self, mut data: Value) -> Result<(), Refusal> {
        data["at"] = json!(self.now());
        data["who"] = json!(who());
        match self.audit(data) {
            Err(refusal) if !at_the_machine() => Err(refusal),
            Err(_) => {
                tracing::warn!("security check: the audit record of a change could not be written");
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// `change` with its record before it; one that is refused after that is recorded as refused.
    pub(super) fn recorded<T>(&self, data: Value, change: impl FnOnce() -> Result<T, Refusal>) -> Result<T, Refusal> {
        self.record_change(data.clone())?;
        change().inspect_err(|refusal| self.record_refused(data, refusal.code))
    }

    /// What was recorded did not happen.
    pub fn record_refused(&self, mut data: Value, code: &str) {
        data["refused"] = json!(code);
        // The first record is there, and there is nothing left to refuse.
        let _ = self.record_change(data);
    }

    /// A phone that reads a secret leaves a record (P6): the window's page reads them with every look at the list.
    pub(super) fn record_read(&self, what: &str, of: &str, id: &str) -> Result<(), Refusal> {
        if at_the_machine() {
            return Ok(());
        }
        let mut data = json!({"phase": "read", "what": what});
        data[of] = json!(id);
        self.record_change(data)
    }

    /// The record of `PUT /api/settings` with this patch: which switches it changes. `None` when it changes none, or is refused anyway.
    pub fn switches_record(&self, patch: &Value) -> Option<Value> {
        let patch = patch.get(KEY)?;
        let before = self.deps.settings.read().unwrap().clone();
        let mut after = before.clone();
        after.patch(json!({ KEY: patch })).ok()?;
        let changed = switched(&before.seccheck_config(), &after.seccheck_config());
        (!changed.is_empty()).then(|| json!({"phase": "settings", "changed": changed}))
    }

    /// The self test from a route (P8): one at a time, recorded first, on built fixtures only. Its lines.
    pub(super) async fn selftest(&self, check: Option<&str>) -> Result<Vec<String>, Refusal> {
        if check.is_some_and(|c| checks::check(c).is_none()) {
            return Err(Refusal::new("unknown_check", "there is no such check"));
        }
        if !self.config().enabled {
            return Err(Refusal::new("off", "security checks are switched off"));
        }
        let _one = self.selftesting.try_lock().map_err(|_| Refusal::new("busy", "the self test is running: try again when it has finished"))?;
        self.audit(json!({"phase": "selftest", "check": check, "at": self.now(), "who": who()}))?;
        let failed = |why: String| Refusal::new("selftest_failed", format!("the self test could not be done: {why}"));
        let text = tokio::time::timeout(SELFTEST_LIMIT, selftest::run(check, self.deps.sandbox.clone())).await.map_err(|_| failed("it took too long".into()))?;
        Ok(text.map_err(failed)?.lines().map(str::to_string).collect())
    }
}

/// The switches that differ, by their fixed names: a switch with its new value, a list only as changed.
fn switched(before: &SeccheckSection, after: &SeccheckSection) -> Map<String, Value> {
    let (b, a) = (&before.signs, &after.signs);
    let rows = [
        ("enabled", before.enabled != after.enabled, json!(after.enabled)),
        ("cloudReports", before.cloud_reports != after.cloud_reports, json!(after.cloud_reports)),
        ("signs.thisPc", b.this_pc != a.this_pc, json!(a.this_pc)),
        ("signs.servers", b.servers != a.servers, json!("changed")),
        ("signs.trusted", b.trusted != a.trusted, json!("changed")),
        ("signs.trustedPrograms", b.trusted_programs != a.trusted_programs, json!("changed")),
    ];
    rows.into_iter().filter(|(_, changed, _)| *changed).map(|(key, _, value)| (key.to_string(), value)).collect()
}
