//! What a run ran with (workflows.md section 28): the hash of its definition and of its checks, the profiles of its workers (their prompt
//! and model) and the model of each worker, written once when the run starts. "Re-run with the same pins" starts a new run from them.
//! The recorded prompt of a profile that holds something that looks like a secret is NOT recorded (only its hash): a recording must not
//! carry a secret to a place it was not in before, and a re-run that needs it is refused with that reason.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::definition::{Definition, Kind, WorkerRef};
use crate::agent::children::{CoderProfile, Profile};

pub const PINS_VERSION: u32 = 1;

/// A worker and the model it was given (an empty model: the conversation's model, whatever it is then).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedModel {
    /// `planner`, `implementer`, `implementer (hard)`, `reviewer`, or a member's name.
    pub who: String,
    pub model: String,
}

/// One profile a worker of the run can use, as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedProfile {
    pub kind: Kind,
    pub name: String,
    /// Of the content below (or of what was not recorded).
    pub hash: String,
    /// Its model ref; empty: the conversation's.
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<Profile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coder: Option<CoderProfile>,
    /// Why the content is not recorded (it holds a secret, or the profile was not found).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pins {
    pub version: u32,
    /// The program that wrote the run: its own prompt texts for the workers' briefs are part of it.
    pub engine: String,
    pub definition_hash: String,
    pub checks_hash: String,
    pub profiles: Vec<PinnedProfile>,
    pub models: Vec<PinnedModel>,
    /// Set on a run that was started from the pins of another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerun_of: Option<String>,
    /// HMAC-SHA256 (hex) of everything above and of the run's id, workflow, project and goal, keyed with a secret of the daemon that
    /// no tool can read (`<config>/runs.secret`, a credential file). A run file that was changed by hand does not match it, so a hash
    /// that stands next to the content (which whoever changed the content can recompute) is not what the re-run trusts.
    #[serde(default)]
    pub mac: String,
}

/// What a signature covers beside the pins: the run they belong to.
pub struct Signed<'a> {
    pub id: &'a str,
    pub workflow: &'a str,
    pub project: &'a str,
    pub goal: &'a str,
}

/// HMAC-SHA256 (RFC 2104) with the `sha2` the pins already use; hex.
pub fn hmac_hex(key: &[u8], msg: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |x: u8| k.iter().map(|b| b ^ x).collect::<Vec<u8>>();
    let mut inner = Sha256::new();
    inner.update(pad(0x36));
    inner.update(msg);
    let mut outer = Sha256::new();
    outer.update(pad(0x5c));
    outer.update(inner.finalize());
    outer.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_of<T: Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn short(hash: &str) -> &str {
    &hash[..hash.len().min(12)]
}

impl PinnedProfile {
    /// Whether the content (or only the hash) of a profile that was found is recorded: what a worker may take from the pin.
    fn recorded(&self) -> bool {
        self.subagent.is_some() || self.coder.is_some()
    }

    pub fn of_subagent(name: &str, found: Option<&Profile>) -> Self {
        match found {
            None => Self { kind: Kind::Subagent, name: name.into(), hash: String::new(), model: String::new(), subagent: None, coder: None, withheld: Some("the profile was not found".into()) },
            Some(p) => {
                let secret = [&p.prompt, &p.description, &p.name, &p.model].into_iter().find_map(|t| crate::secrets::find_secret(t));
                Self {
                    kind: Kind::Subagent,
                    name: name.into(),
                    hash: hash_of(p),
                    model: if secret.is_some() { String::new() } else { p.model.clone() },
                    subagent: secret.is_none().then(|| p.clone()),
                    coder: None,
                    withheld: secret.map(|what| format!("the prompt holds {what}: only its hash is recorded")),
                }
            }
        }
    }

    pub fn of_coder(name: &str, found: Option<&CoderProfile>) -> Self {
        match found {
            None => Self { kind: Kind::Coder, name: name.into(), hash: String::new(), model: String::new(), subagent: None, coder: None, withheld: Some("the profile was not found".into()) },
            Some(p) => {
                // Every text field of the profile, as for a subagent's: a recording must not carry a secret to a place it was not in before.
                let secret = [&p.name, &p.description, &p.model].into_iter().find_map(|t| crate::secrets::find_secret(t));
                Self {
                    kind: Kind::Coder,
                    name: name.into(),
                    hash: hash_of(p),
                    model: if secret.is_some() { String::new() } else { p.model.clone() },
                    subagent: None,
                    coder: secret.is_none().then(|| p.clone()),
                    withheld: secret.map(|what| format!("a field of the profile holds {what}: only its hash is recorded")),
                }
            }
        }
    }

    /// The content hashes to what was recorded (a run file edited by hand does not pass).
    pub fn intact(&self) -> bool {
        match (&self.subagent, &self.coder) {
            (Some(p), _) => hash_of(p) == self.hash,
            (_, Some(p)) => hash_of(p) == self.hash,
            _ => false,
        }
    }
}

impl Pins {
    fn signed_text(&self, run: &Signed) -> Vec<u8> {
        let unsigned = Pins { mac: String::new(), ..self.clone() };
        serde_json::to_vec(&(run.id, run.workflow, run.project, run.goal, unsigned)).unwrap_or_default()
    }

    /// Sign these pins for this run.
    pub fn sign(&mut self, key: &[u8], run: &Signed) {
        self.mac = hmac_hex(key, &self.signed_text(run));
    }

    /// Whether these pins are what the daemon wrote for this run: `Err` says why not.
    pub fn verify(&self, key: Option<&[u8]>, run: &Signed) -> Result<(), String> {
        let Some(key) = key else { return Err("this daemon has no key to check the run's record with".into()) };
        if self.mac.is_empty() {
            return Err("the run's record is not signed (it was made before records were signed, or its signature was removed)".into());
        }
        let want = hmac_hex(key, &self.signed_text(run));
        let same = want.len() == self.mac.len() && want.bytes().zip(self.mac.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0;
        if same {
            Ok(())
        } else {
            Err("the run's record does not carry the daemon's signature: its file was changed since the daemon wrote it".into())
        }
    }

    pub fn profile(&self, kind: Kind, name: &str) -> Option<&PinnedProfile> {
        self.profiles.iter().find(|p| p.kind == kind && p.name == name)
    }

    /// The profile a subagent worker runs with: TODAY's (its tool groups, read-only, iterations, name, description: what it may do is
    /// what the owner allows now), with only the prompt and the model taken from the record. A profile whose content was not
    /// recorded (a secret) is today's as a whole.
    pub fn subagent_today(&self, today: Profile) -> Profile {
        match self.profile(Kind::Subagent, &today.name).filter(|p| p.recorded()) {
            Some(PinnedProfile { subagent: Some(rec), model, .. }) => Profile { prompt: rec.prompt.clone(), model: model.clone(), ..today },
            _ => today,
        }
    }

    /// The same for a coder: a coding agent profile has no prompt, so only the model is the record's; the tool, the mode and the
    /// skipping of the tool's own checks are today's.
    pub fn coder_today(&self, today: CoderProfile) -> CoderProfile {
        match self.profile(Kind::Coder, &today.name).filter(|p| p.recorded()) {
            Some(pin) => CoderProfile { model: pin.model.clone(), ..today },
            None => today,
        }
    }

    /// The model a subagent worker of `name` will run with when it has none of its own: the recorded one, else today's `fallback`.
    pub fn model_of_subagent(&self, name: &str, fallback: &str) -> String {
        self.profile(Kind::Subagent, name).filter(|p| p.recorded()).map_or_else(|| fallback.to_string(), |p| p.model.clone())
    }

    /// Every model ref the run named: the workers' and the profiles'.
    pub fn model_refs(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self.models.iter().filter(|m| !m.model.trim().is_empty()).map(|m| (m.who.clone(), m.model.clone())).collect();
        out.extend(self.profiles.iter().filter(|p| !p.model.trim().is_empty()).map(|p| (format!("the profile {}", p.name), p.model.clone())));
        out.sort();
        out.dedup();
        out
    }

    /// What stops a re-run before anything is looked up today: an edited definition or profile, a prompt that was not recorded.
    pub fn unusable(&self, def: &Definition) -> Option<String> {
        if self.version != PINS_VERSION {
            return Some(format!("its pins are of version {}, this program reads {PINS_VERSION}", self.version));
        }
        if hash_of(def) != self.definition_hash {
            return Some("the recorded definition does not match its hash (the run's file was changed)".into());
        }
        if hash_of(&def.checks) != self.checks_hash {
            return Some("the recorded checks do not match their hash (the run's file was changed)".into());
        }
        for p in &self.profiles {
            if let Some(why) = &p.withheld {
                return Some(format!("the profile '{}': {why}", p.name));
            }
            if !p.intact() {
                return Some(format!("the recorded profile '{}' does not match its hash (the run's file was changed)", p.name));
            }
        }
        None
    }
}

/// Every worker the definition can start: the steps', the hard one, the team's.
pub fn workers_of(def: &Definition) -> Vec<WorkerRef> {
    let mut out: Vec<WorkerRef> = Vec::new();
    let mut add = |w: &WorkerRef| {
        if !out.contains(w) {
            out.push(w.clone());
        }
    };
    for s in &def.steps {
        s.worker.iter().for_each(&mut add);
        s.hard.iter().for_each(|h| add(&h.worker));
    }
    def.team.iter().for_each(|m| add(&m.worker));
    out
}

/// The workers and the model each was given, in the definition's order.
pub fn models_of(def: &Definition, profile_model: &dyn Fn(&WorkerRef) -> String) -> Vec<PinnedModel> {
    let mut out = Vec::new();
    let mut push = |who: String, w: &WorkerRef, model: &Option<String>| {
        out.push(PinnedModel { who, model: model.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| profile_model(w)) });
    };
    for s in &def.steps {
        if let Some(w) = &s.worker {
            push(s.role.word().to_string(), w, &s.model);
        }
        if let Some(h) = &s.hard {
            push(format!("{} (hard)", s.role.word()), &h.worker, &h.model);
        }
    }
    for m in &def.team {
        push(m.name.clone(), &m.worker, &m.model);
    }
    out
}

#[cfg(test)]
mod tests;
