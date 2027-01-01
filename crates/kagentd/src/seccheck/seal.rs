//! The seal of `settings.seccheck` (security-checks.md section 4; security work): the SHA-256 of the section as the owner's routes last
//! saved it, kept in the store. A section with another hash was changed outside KAgent: the switch and `cloudReports` count as off and
//! no run starts until the owner confirms it.

use sha2::{Digest, Sha256};

use super::settings::SeccheckSection;
use super::SecCheck;

fn hash(section: &SeccheckSection) -> String {
    // The fields of the struct, always in the same order.
    let json = serde_json::to_vec(section).unwrap_or_default();
    Sha256::digest(&json).iter().map(|b| format!("{b:02x}")).collect()
}

impl SecCheck {
    /// Whether this is the section that was sealed. A store that cannot be read: no.
    pub fn matches_seal(&self, section: &SeccheckSection) -> bool {
        self.store.seal().is_ok_and(|s| s.is_some_and(|s| s == hash(section)))
    }

    pub fn seal(&self, section: &SeccheckSection) -> rusqlite::Result<()> {
        self.store.set_seal(&hash(section))
    }

    /// Whether the section was changed outside KAgent (also: it cannot be read).
    pub fn changed_outside(&self) -> bool {
        let section = self.deps.settings.read().unwrap().seccheck_section();
        !section.is_ok_and(|s| self.matches_seal(&s))
    }

    /// Seals the section as it is now: after the owner's own route saved it, and only when it matched before.
    pub fn seal_current(&self) {
        let section = self.deps.settings.read().unwrap().seccheck_section();
        if let Ok(section) = section {
            if let Err(e) = self.seal(&section) {
                tracing::warn!("security check: the settings could not be sealed, so they count as changed outside: {e}");
            }
        }
    }
}
