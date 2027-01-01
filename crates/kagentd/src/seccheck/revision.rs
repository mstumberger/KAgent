//! The revision of `settings.seccheck` (security-checks.md section 4, R1 to R5; security work): what a change was made from. The lists are
//! saved whole, so a change or a confirm that names another revision than the one that stands is refused and nothing is written.

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::settings::KEY;
use super::Refusal;
use crate::settings::Settings;

const FIELD: &str = "revision";

/// The revision of the section as it stands. One that cannot be read has one too, so that a repair of it is held to the same rule.
pub fn of(settings: &Settings) -> String {
    let text = match settings.seccheck_section() {
        // The fields of the struct, always in the same order.
        Ok(section) => serde_json::to_string(&section).unwrap_or_default(),
        Err(_) => format!("unreadable {}", settings.extra.get(KEY).unwrap_or(&Value::Null)),
    };
    let hash = Sha256::new().chain_update("KAgent seccheck revision v1\n").chain_update(text).finalize();
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a request that names `seen` may write. Call it under the lock under which the section is written. None named: as before (R5).
pub fn check(seen: Option<&str>, settings: &Settings) -> Result<(), Refusal> {
    match seen {
        Some(seen) if seen != of(settings) => Err(Refusal::new(
            "revision_changed",
            "The settings of the security checks were changed somewhere else in the meantime, so nothing was saved. Look at them as they are now, then make your change again.",
        )),
        _ => Ok(()),
    }
}

/// Takes the revision out of a patch of `PUT /api/settings`: it is compared, never stored.
pub fn take(patch: &mut Value) -> Result<Option<String>, Refusal> {
    match patch.get_mut(KEY).and_then(Value::as_object_mut).and_then(|section| section.remove(FIELD)) {
        None => Ok(None),
        Some(Value::String(seen)) => Ok(Some(seen)),
        Some(_) => Err(bad()),
    }
}

/// The revision in the body of a confirm: nothing, `{}` or `{revision}`.
pub fn of_confirm(body: &[u8]) -> Result<Option<String>, Refusal> {
    if body.is_empty() {
        return Ok(None);
    }
    let Ok(Value::Object(mut asked)) = serde_json::from_slice::<Value>(body) else { return Err(bad()) };
    match (asked.remove(FIELD), asked.is_empty()) {
        (None, true) => Ok(None),
        (Some(Value::String(seen)), true) => Ok(Some(seen)),
        _ => Err(bad()),
    }
}

fn bad() -> Refusal {
    Refusal::new("bad_revision", "revision is the text that GET /api/seccheck gave, and a confirm takes nothing else")
}
