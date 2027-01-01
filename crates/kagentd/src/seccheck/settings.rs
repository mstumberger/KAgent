//! `settings.seccheck` (security-checks.md section 4, config.md section 38; security work): the switch and the owner's targets. The whole
//! section is a protected key; `targets` are written by the routes of section 11 only.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::host;
use super::signs_settings::SignsSection;
use crate::sections::SectionError;
use crate::settings::Settings;

pub const KEY: &str = "seccheck";
pub const TARGETS_MAX: usize = 50;
pub const LABEL_MAX: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Repo,
    Site,
    Server,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Site => "site",
            Self::Server => "server",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    /// Made by the daemon.
    pub id: String,
    pub kind: Kind,
    /// Normalised (section 5).
    pub value: String,
    pub label: String,
    pub added_at: String,
    /// A repository only: a deep audit may send its code to a cloud model (section 21.2). Only the owner's own route sets it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud_code: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SeccheckSection {
    /// The one switch: off, no model sees the tool and every run is refused.
    pub enabled: bool,
    /// The details of findings may go to a model that is not local (section 10).
    pub cloud_reports: bool,
    pub targets: Vec<Target>,
    /// The attack signs (section 19): the watched servers and the trusted addresses.
    #[serde(skip_serializing_if = "SignsSection::is_empty")]
    pub signs: SignsSection,
}

impl SeccheckSection {
    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.id == id)
    }

    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| Err(SectionError::Invalid { key: KEY.into(), message });
        if self.targets.len() > TARGETS_MAX {
            return bad(format!("at most {TARGETS_MAX} targets"));
        }
        if let Err(message) = self.signs.validate() {
            return bad(message);
        }
        let (mut ids, mut values) = (HashSet::new(), HashSet::new());
        for (i, t) in self.targets.iter().enumerate() {
            let n = i + 1;
            if !t.id.strip_prefix("t_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit())) || !ids.insert(&t.id) {
                return bad(format!("target {n}: the id is not one the daemon made"));
            }
            let value_ok = match t.kind {
                Kind::Repo => t.value.starts_with('/') && !t.value.chars().any(char::is_control),
                Kind::Site => host::site(&t.value).is_ok_and(|v| v == t.value),
                Kind::Server => host::alias(&t.value).is_ok(),
            };
            if !value_ok {
                return bad(format!("target {n}: the value is not a {}", t.kind.word()));
            }
            if t.cloud_code && t.kind != Kind::Repo {
                return bad(format!("target {n}: cloudCode is for a repo only"));
            }
            if label(&t.label).is_none_or(|l| l != t.label) {
                return bad(format!("target {n}: the label is one line of 1 to {LABEL_MAX} characters"));
            }
            if !values.insert((t.kind, &t.value)) {
                return bad(format!("target {n}: it is on the list twice"));
            }
        }
        Ok(())
    }
}

/// A settings answer for a paired device (section 4): of the section it gets the switch and nothing else.
pub fn for_phone(settings: &mut serde_json::Value) {
    let Some(all) = settings.as_object_mut() else { return };
    if let Some(section) = all.get_mut(KEY) {
        let enabled = section.get("enabled") == Some(&serde_json::Value::Bool(true));
        *section = serde_json::json!({"enabled": enabled});
    }
}

/// `for_phone` when a paired device stands behind this request.
pub fn answer(mut settings: serde_json::Value) -> serde_json::Value {
    if kagent_core::audit::remote::current().is_some() {
        for_phone(&mut settings);
    }
    settings
}

/// A label as stored: trimmed, one line, 1 to 60 characters, nothing hidden.
pub fn label(raw: &str) -> Option<String> {
    let l = raw.trim();
    (!l.is_empty() && l.chars().count() <= LABEL_MAX && !l.chars().any(|c| c.is_control() || kagent_core::safety::hidden_char(c))).then(|| l.to_string())
}

impl Settings {
    /// A section that cannot be read counts as off; the file keeps what it holds.
    pub fn seccheck_config(&self) -> SeccheckSection {
        self.seccheck_section().unwrap_or_default()
    }

    /// The section, or why it cannot be read (then nothing writes it).
    pub fn seccheck_section(&self) -> Result<SeccheckSection, SectionError> {
        let section = self.section::<SeccheckSection>(KEY)?;
        section.validate()?;
        Ok(section)
    }
}
