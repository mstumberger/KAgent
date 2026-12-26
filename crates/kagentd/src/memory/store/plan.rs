//! The checks of a save against what the store holds (moved from store.rs).

use kagent_core::skills::frontmatter;

use super::super::file;
use super::super::guard::{self, REFUSED};
use super::super::{is_core, is_reserved_name, Memory, MemoryError, MemorySource, SaveMode, INDEX, INDEX_MAP, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_FILES};
use super::Planned;

pub(super) fn unknown(name: &str) -> String {
    format!("there is no memory named '{name}'")
}

/// Check a new memory against what the store holds.
pub(super) fn plan_new(all: &[Memory], new: &super::super::NewMemory, replaces: Option<&str>, mode: SaveMode, today: chrono::NaiveDate) -> Result<Planned, MemoryError> {
    use MemoryError as E;
    let name = new.name.trim();
    if !frontmatter::valid_name(name) {
        return Err(E::Invalid(format!("the name '{}' is not valid: lowercase letters, digits and hyphens, a letter or a digit first, at most 64 characters", new.name.trim())));
    }
    if is_core(name) {
        return Err(E::Core(format!("'{name}' is a core file: change its text in Settings -> Memory, or choose another name")));
    }
    if is_reserved_name(name) {
        let file = if name.eq_ignore_ascii_case("index") { INDEX_MAP } else { INDEX };
        return Err(E::Invalid(format!("'{name}' would overwrite the index {file}: choose another name")));
    }
    let body = new.body.trim();
    if body.is_empty() {
        return Err(E::Invalid("the content is empty: write the fact to remember".into()));
    }
    let description = file::one_line(&new.description);
    check_text(name, &description, body)?;
    let existing = all.iter().find(|m| m.name == name);
    // Create never writes over a file: the browser capture answers the name it found (extension.md section 7), the owner's POST and
    // the import say it exists.
    if mode == SaveMode::Create && existing.is_some() {
        return Err(E::Exists(format!("a memory named '{name}' exists already; change it instead")));
    }
    // A held memory (memory.md section 11.1: an import or a capture not accepted) is the owner's to accept or reject: no other writer
    // saves over it or replaces it, and the answer says no more than that the name cannot be used (replacing answers as for an
    // unknown name). Checked under the lock.
    let other_writer = !matches!(new.source, MemorySource::User | MemorySource::Import);
    if other_writer && existing.is_some_and(Memory::held) {
        return Err(E::Invalid(format!("the name '{name}' cannot be used: choose another name")));
    }
    // A page cannot fill the store with candidates: counted here, under the lock (memory.md section 11).
    if existing.is_none() && new.source == MemorySource::Capture && all.iter().filter(|m| m.source == MemorySource::Capture && m.held() && !m.superseded(today)).count() >= super::super::MAX_WAITING_CAPTURES {
        return Err(E::Waiting);
    }
    // A memory of one project is not overwritten from a turn of another, or of none (memory.md section 12.1).
    if existing.is_some_and(|m| m.project.is_some() && m.project != new.project) {
        return Err(E::Exists(format!("a memory named '{name}' exists and belongs to another project: choose another name")));
    }
    let old = match replaces.map(str::trim).filter(|r| !r.is_empty()) {
        Some(old) if old == name => return Err(E::Invalid("a memory cannot replace itself: save it under its own name, without replaces".into())),
        Some(old) if is_core(old) => return Err(E::Core(format!("'{old}' is a core file and is not replaced: change its text in Settings -> Memory"))),
        // No writer replaces a held memory, the owner's own save included (the owner rejects one with Delete or Forget): `save` never
        // hands a held memory back as the one it replaced (memory.md section 11.1).
        Some(old) => Some(all.iter().find(|m| m.name == old && !m.held()).cloned().ok_or_else(|| E::Unknown(format!("there is no memory named '{old}' to replace")))?),
        None => None,
    };
    if existing.is_none() && all.len() >= MAX_FILES {
        return Err(E::Full);
    }
    let description = if description.is_empty() { file::first_line(body, super::super::LINE_DESCRIPTION_CHARS) } else { description };
    Ok(Planned {
        memory: Memory {
            name: name.to_string(),
            description,
            body: body.to_string(),
            r#type: new.r#type,
            created: today,
            updated: today,
            source: new.source,
            reviewed: new.source == MemorySource::User,
            valid_until: None,
            superseded_by: None,
            project: new.project.clone(),
            modified: None,
            bytes: 0,
            origin: new.origin.clone(),
        },
        existed: existing.is_some(),
        old,
    })
}

/// What a stored memory must keep to: not empty (a core file may be cleared), within
/// the limits, and no secret (memory.md section 4).
pub(super) fn check_stored(m: &Memory) -> Result<(), MemoryError> {
    if !m.is_core() && m.body.trim().is_empty() {
        return Err(MemoryError::Invalid("the content is empty: write the fact to remember".into()));
    }
    check_text(&m.name, &m.description, m.body.trim())
}

fn check_text(name: &str, description: &str, body: &str) -> Result<(), MemoryError> {
    if body.chars().count() > MAX_BODY_CHARS {
        return Err(MemoryError::Invalid(format!("the content has {} characters; at most {MAX_BODY_CHARS} are kept", body.chars().count())));
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(MemoryError::Invalid(format!("the description has {} characters; at most {MAX_DESCRIPTION_CHARS} are kept", description.chars().count())));
    }
    if let Some(looks) = guard::find_secret(&format!("{description}\n{body}")) {
        return Err(MemoryError::Invalid(format!("memory '{name}': {REFUSED} (it looks like {looks})")));
    }
    Ok(())
}
