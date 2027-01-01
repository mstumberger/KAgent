//! The owner's list of targets (security-checks.md sections 5 and 11): added and removed by the routes only, each with its proof state.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::signs_run;
use super::settings::{self, Kind, SeccheckSection, Target, TARGETS_MAX};
use super::{git, host, internal, revision, Refusal, SecCheck};
use crate::net::guard::clean;

/// A repository as stored: an existing folder inside the home (not the home itself) by its real path, with a `.git` that KAgent's
/// hardened git accepts.
pub fn repo_folder(raw: &str, home: &Path) -> Result<PathBuf, String> {
    let home = std::fs::canonicalize(home).map_err(|_| "the home folder cannot be read".to_string())?;
    let written = match raw.trim().strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(raw.trim()),
    };
    if !written.is_absolute() {
        return Err("give the folder as an absolute path or with ~/".into());
    }
    let real = std::fs::canonicalize(&written).map_err(|_| "the folder does not exist".to_string())?;
    if real == home || !real.starts_with(&home) {
        return Err("the folder must be inside your home folder, and not the home folder itself".into());
    }
    if !real.is_dir() || real.to_str().is_none_or(|p| p.chars().any(char::is_control)) {
        return Err("it is not a folder".into());
    }
    if std::fs::symlink_metadata(real.join(".git")).is_err() {
        return Err("the folder has no .git".into());
    }
    match kagent_core::gitsafe::gitdir_problem(&real) {
        Some(_) => Err("its .git is not one KAgent runs git in".into()),
        // An empty or broken `.git`: git must see this very folder as a repository, not one above it.
        None if !git::is_toplevel(&real) => Err("its .git is not the repository of this folder".into()),
        None => Ok(real),
    }
}

impl SecCheck {
    /// Changes the section under the settings lock, validates and saves it; nothing is saved when that fails, and a section that cannot
    /// be read is never overwritten. The owner's change is sealed, unless the section had been changed outside before it: then only
    /// `confirm` seals it again.
    fn edit<T>(&self, confirm: bool, change: impl FnOnce(&mut SeccheckSection) -> Result<T, Refusal>) -> Result<T, Refusal> {
        self.edit_seen(None, confirm, change)
    }

    /// `edit` for a request that names the revision it was made from (section 4, R3).
    fn edit_seen<T>(&self, seen: Option<&str>, confirm: bool, change: impl FnOnce(&mut SeccheckSection) -> Result<T, Refusal>) -> Result<T, Refusal> {
        let mut s = self.deps.settings.write().unwrap();
        revision::check(seen, &s)?;
        let mut section = s.seccheck_section().map_err(|e| Refusal::new("unreadable", format!("settings.seccheck cannot be read, so it is not changed: {e}")))?;
        let seal = confirm || self.matches_seal(&section);
        let out = change(&mut section)?;
        section.validate().map_err(|e| Refusal::new("bad_target", e.to_string()))?;
        let before = s.clone();
        s.extra.insert(settings::KEY.into(), serde_json::to_value(&section).map_err(internal)?);
        if let Err(e) = s.save(&self.deps.settings_path) {
            *s = before;
            return Err(internal(e));
        }
        if seal {
            self.seal(&section).map_err(internal)?;
        }
        Ok(out)
    }

    /// The section as a confirm puts it in force: without the targets that have no proof row.
    fn confirmable(&self, section: &mut SeccheckSection) -> Result<(), Refusal> {
        let mut kept = Vec::new();
        for mut t in std::mem::take(&mut section.targets) {
            // Confirming a list is no yes to sending code away (section 21.2).
            t.cloud_code = false;
            if self.store.has_proof_row(&t).map_err(internal)? {
                kept.push(t);
            }
        }
        section.targets = kept;
        Ok(())
    }

    /// The owner confirms the list after a change from outside: the section is read and validated again, a target without a proof row
    /// goes, and it is sealed. The record before it says which switches are in force from then on; it is made of the very section that is
    /// saved, under the settings lock. `seen`: the revision of the section the owner looked at.
    pub fn confirm_settings(&self, seen: Option<&str>) -> Result<(), Refusal> {
        let mut recorded = None;
        let done = self.edit_seen(seen, true, |section| {
            self.confirmable(section)?;
            let record = json!({"phase": "settings-confirm", "inForce": switches(section)});
            self.record_change(record.clone())?;
            recorded = Some(record);
            Ok(())
        });
        if let (Err(refusal), Some(record)) = (&done, recorded) {
            self.record_refused(record, refusal.code);
        }
        done
    }

    /// What a confirm of this section would put in force (section 4).
    pub(super) fn pending(&self, mut section: SeccheckSection) -> Result<Value, Refusal> {
        self.confirmable(&mut section)?;
        Ok(switches(&section))
    }

    #[cfg(test)]
    pub fn add_target(&self, kind: Kind, value: &str, label: Option<&str>) -> Result<Target, Refusal> {
        self.add_target_as(new_id(), kind, value, label)
    }

    /// Adds a target under an id that was made before (`new_id`), so the audit record can name it first.
    pub fn add_target_as(&self, id: String, kind: Kind, value: &str, label: Option<&str>) -> Result<Target, Refusal> {
        let bad = |why: String| Refusal::new("bad_target", why);
        let value = match kind {
            Kind::Repo => repo_folder(value, &self.deps.home).map_err(bad)?.to_string_lossy().to_string(),
            Kind::Site => host::site(value).map_err(bad)?,
            Kind::Server => host::alias(value).map_err(bad)?,
        };
        let label = match label.map(str::trim).filter(|l| !l.is_empty()) {
            Some(l) => settings::label(l).ok_or_else(|| bad("the label is one line of 1 to 60 characters".into()))?,
            // Cut from the value: one line, nothing hidden, trimmed, as `validate` asks.
            None => clean::line(&value, settings::LABEL_MAX).trim().to_string(),
        };
        let now = self.now();
        let added_at = chrono::DateTime::from_timestamp(now, 0).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let target = Target { id, kind, value, label, added_at, cloud_code: false };
        self.edit(false, |section| {
            if section.targets.iter().any(|t| t.kind == target.kind && t.value == target.value) {
                return Err(Refusal::new("duplicate", "this target is already on the list"));
            }
            if section.targets.len() >= TARGETS_MAX {
                return Err(Refusal::new("too_many", format!("the list holds at most {TARGETS_MAX} targets")));
            }
            // A repository is proven by the registration itself; a site and a server get their token.
            let token = if kind != Kind::Repo { uuid::Uuid::new_v4().simple().to_string() } else { String::new() };
            self.store.register(&target, &token, (kind == Kind::Repo).then_some(now)).map_err(internal)?;
            section.targets.push(target.clone());
            Ok(())
        })?;
        Ok(target)
    }

    /// The owner's switch of one repository: a deep audit may send its code to a cloud model (section 21.2). Recorded first.
    pub fn set_cloud_code(&self, id: &str, on: bool, who: &str) -> Result<Target, Refusal> {
        self.confirmed()?;
        if self.target(id)?.kind != Kind::Repo {
            return Err(Refusal::new("wrong_kind", "only a repository has this switch"));
        }
        self.audit(json!({"phase": "cloud-code", "target": id, "on": on, "at": self.now(), "who": who}))?;
        self.edit(false, |section| {
            let target = section.targets.iter_mut().find(|t| t.id == id).ok_or_else(no_target)?;
            target.cloud_code = on;
            Ok(target.clone())
        })
    }

    /// Removes the target with everything kept about it.
    pub fn remove_target(&self, id: &str) -> Result<(), Refusal> {
        // Under the run map's lock, so no run starts on a target that is being removed.
        let running = self.running();
        // A pass of the attack signs is not a run the owner started: it is stopped, not waited for.
        match running.get(id) {
            Some(going) if going.run == signs_run::SLOT => going.stop.cancel(),
            Some(_) => return Err(Refusal::new("busy", "a run of this target is going on: stop it first")),
            None => {}
        }
        self.edit(false, |section| {
            let at = section.targets.iter().position(|t| t.id == id).ok_or_else(no_target)?;
            self.store.forget(id).map_err(internal)?;
            section.targets.remove(at);
            section.signs.servers.retain(|s| s.target != id);
            Ok(())
        })
    }

    /// A target of the list by its id; an address or a free word is not one.
    pub fn target(&self, id: &str) -> Result<Target, Refusal> {
        self.config().target(id).cloned().ok_or_else(no_target)
    }
}

/// The switches of a section, and how many servers' logs are read while it is on.
fn switches(section: &SeccheckSection) -> Value {
    let watched = section.signs.servers.iter().filter(|s| section.target(&s.target).is_some()).count();
    json!({"enabled": section.enabled, "cloudReports": section.cloud_reports, "thisPc": section.signs.this_pc, "watchedServers": watched})
}

pub fn new_id() -> String {
    format!("t_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

fn no_target() -> Refusal {
    Refusal::new("not_found", "no target of the list has this id")
}
