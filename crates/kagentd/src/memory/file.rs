//! The memory file format (memory.md section 1): frontmatter and body. Name, description
//! and body are read with the skills parser (`frontmatter::parse`), so quoted scalars and
//! block scalars read back; the other keys are plain `key: value` lines, read here.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use kagent_core::skills::frontmatter;

use super::{Memory, MemorySource, MemoryType, Origin, MACHINE, USER};

/// The type of a core file; `None` for a topic memory.
pub(super) fn core_type(name: &str) -> Option<MemoryType> {
    match name {
        USER => Some(MemoryType::User),
        MACHINE => Some(MemoryType::Machine),
        _ => None,
    }
}

/// The memory in the file `name` (`raw` is the file). `None` when its frontmatter names
/// a memory that is not a valid id. A key that is missing, or not understood, takes its
/// default: a file without `source` and `reviewed` is the owner's. A file without
/// frontmatter is all body (the core files are written so).
pub(super) fn parse(name: &str, raw: &str, today: NaiveDate) -> Option<Memory> {
    let doc = frontmatter::parse(raw)?;
    let core = core_type(name);
    let mut m = Memory {
        name: name.to_string(),
        description: if has_frontmatter(raw) { doc.description.trim().to_string() } else { String::new() },
        body: doc.body,
        r#type: core.unwrap_or_default(),
        created: today,
        updated: today,
        source: MemorySource::User,
        reviewed: true,
        valid_until: None,
        superseded_by: None,
        project: None,
        modified: None,
        bytes: raw.len() as u64,
        origin: None,
    };
    let (mut created, mut updated) = (None, None);
    let mut origin = OriginKeys::default();
    for (key, written) in scalars(raw) {
        let value = unquote(written);
        match key {
            "type" if core.is_none() => m.r#type = MemoryType::parse(value).unwrap_or_default(),
            "created" => created = date(value),
            "updated" => updated = date(value),
            "source" => m.source = MemorySource::parse(value).unwrap_or_default(),
            "reviewed" => m.reviewed = value.eq_ignore_ascii_case("true"),
            "validUntil" if core.is_none() => m.valid_until = date(value),
            "supersededBy" if core.is_none() => m.superseded_by = (!value.is_empty()).then(|| value.to_string()),
            // A core file never carries a project (memory.md section 12.1).
            "project" if core.is_none() => m.project = (!value.is_empty()).then(|| value.to_string()),
            "importedFrom" => origin.from = Some(value.to_string()),
            "importedPath" => origin.path = Some(path_value(written)),
            "importedHash" => origin.hash = Some(value.to_string()),
            "importedAt" => origin.at = Some(value.to_string()),
            _ => {}
        }
    }
    if core.is_none() {
        m.origin = origin.complete();
    }
    m.created = created.unwrap_or(today);
    m.updated = updated.or(created).unwrap_or(today);
    Some(m)
}

/// The file of a memory: its frontmatter (a core file has none), then its body.
pub(super) fn render(m: &Memory) -> String {
    let mut out = String::new();
    if core_type(&m.name).is_none() {
        out.push_str("---\n");
        out.push_str(&format!("name: {}\n", m.name));
        out.push_str(&format!("description: {}\n", description_line(&m.description)));
        out.push_str(&format!("type: {}\n", m.r#type.as_str()));
        out.push_str(&format!("created: {}\n", m.created));
        out.push_str(&format!("updated: {}\n", m.updated));
        out.push_str(&format!("source: {}\n", m.source.as_str()));
        out.push_str(&format!("reviewed: {}\n", m.reviewed));
        if let Some(day) = m.valid_until {
            out.push_str(&format!("validUntil: {day}\n"));
        }
        if let Some(by) = &m.superseded_by {
            out.push_str(&format!("supersededBy: {by}\n"));
        }
        if let Some(project) = &m.project {
            out.push_str(&format!("project: {}\n", one_line(project)));
        }
        // An origin whose agent or hash is not valid is not written (it would not read back): the memory keeps its source and state.
        if let Some(o) = m.origin.as_ref().filter(|o| valid_from(&o.from) && valid_hash(&o.hash)) {
            out.push_str(&format!("importedFrom: {}\n", o.from));
            // A JSON string: a quote, a backslash or a control character (a newline in a folder name) is escaped, so the path
            // stays one line and reads back exactly.
            out.push_str(&format!("importedPath: {}\n", serde_json::to_string(&o.path).expect("a string")));
            out.push_str(&format!("importedHash: {}\n", o.hash));
            out.push_str(&format!("importedAt: {}\n", o.at.to_rfc3339_opts(SecondsFormat::AutoSi, true)));
        }
        out.push_str("---\n");
    }
    let body = m.body.trim();
    out.push_str(body);
    if !body.is_empty() {
        out.push('\n');
    }
    out
}

/// The four origin keys as read; an origin only when all four are there and valid (memory.md section 1).
#[derive(Default)]
struct OriginKeys {
    from: Option<String>,
    path: Option<Option<String>>,
    hash: Option<String>,
    at: Option<String>,
}

impl OriginKeys {
    fn complete(self) -> Option<Origin> {
        let from = self.from.filter(|f| valid_from(f))?;
        let path = self.path.flatten().filter(|p| !p.is_empty() && !p.chars().any(char::is_control))?;
        let hash = self.hash.filter(|h| valid_hash(h))?;
        let at = DateTime::parse_from_rfc3339(self.at.as_deref()?).ok()?.with_timezone(&Utc);
        Some(Origin { from, path, hash, at })
    }
}

/// `importedPath` as written: a JSON string (how KAgent writes it); a value in any other form (a hand edit) is taken as it is,
/// without its quotes. `None` for a JSON string that does not parse.
fn path_value(written: &str) -> Option<String> {
    if written.starts_with('"') { serde_json::from_str::<String>(written).ok() } else { Some(unquote(written).to_string()) }
}

/// The agent of an origin: `[a-z0-9-]`, at most 32 characters, a letter or a digit first.
fn valid_from(from: &str) -> bool {
    (1..=32).contains(&from.len()) && from.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !from.starts_with('-')
}

/// `sha256:` and 64 lowercase hex digits.
fn valid_hash(hash: &str) -> bool {
    hash.strip_prefix("sha256:").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The description as written after `description:`. Plain, unless a plain scalar would
/// not read back (one that starts with a quote, a comment mark or a block mark): then a
/// quoted string.
fn description_line(description: &str) -> String {
    if description.is_empty() {
        return String::new();
    }
    if description.starts_with(['"', '\'', '#', '>', '|']) { serde_json::to_string(description).expect("a string") } else { description.to_string() }
}

/// The text on one line, without control characters: what a description is stored as.
pub(super) fn one_line(text: &str) -> String {
    text.chars().filter(|c| c.is_whitespace() || !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first line with text, cut to `max` characters: what stands in for a missing
/// description.
pub(super) fn first_line(text: &str, max: usize) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map_or_else(String::new, |l| l.chars().take(max).collect())
}

fn has_frontmatter(raw: &str) -> bool {
    raw.strip_prefix('\u{feff}').unwrap_or(raw).lines().next().is_some_and(|first| first.trim_end() == "---")
}

/// The `type:` value as written in the frontmatter, if any. The migration tells an
/// unknown type apart from a missing one (memory.md section 13.3): `parse` would load
/// both as the default `user`.
pub(super) fn raw_type(raw: &str) -> Option<String> {
    scalars(raw).into_iter().find(|(key, _)| *key == "type").map(|(_, value)| unquote(value).to_string())
}

/// The `key: value` lines of the frontmatter, in the order of the file.
fn scalars(raw: &str) -> Vec<(&str, &str)> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut lines = raw.lines();
    if !lines.next().is_some_and(|first| first.trim_end() == "---") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim_end() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        // A comment, or a line inside a block scalar, is no key.
        if key.starts_with([' ', '\t', '#']) {
            continue;
        }
        out.push((key.trim(), value.trim()));
    }
    out
}

/// `YYYY-MM-DD`, also at the start of a longer timestamp; `None` in any other form.
fn date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.get(..10).unwrap_or(value), "%Y-%m-%d").ok()
}

/// A value without the quotes a hand-written file may have around it.
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'"' | b'\'') && bytes[bytes.len() - 1] == bytes[0] { &value[1..value.len() - 1] } else { value }
}

/// Write `text` to `path` in one step, readable by the owner only (memory.md section 8:
/// the files are 0600, the folder 0700, because a folder of 0600 could not be entered).
pub(super) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    kagent_core::atomic::write_with(path, text.as_bytes(), kagent_core::atomic::Options::PRIVATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::parse_from_str("2026-11-25", "%Y-%m-%d").unwrap()
    }

    fn day(d: &str) -> NaiveDate {
        NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn a_memory_round_trips_through_its_file() {
        // The example of memory.md section 1.
        let mut router = Memory::sample(
            "router",
            MemoryType::Machine,
            "2026-11-24",
            "home router address, admin user, where its config is kept",
            "MikroTik hEX at 192.168.88.1, user kagent-ro. Setup notes are in ~/Documents/router.",
        );
        router.source = MemorySource::Agent;
        router.reviewed = false;
        let text = render(&router);
        assert!(
            text.starts_with("---\nname: router\ndescription: home router address, admin user, where its config is kept\ntype: machine\ncreated: 2026-01-01\nupdated: 2026-11-24\nsource: agent\nreviewed: false\n---\nMikroTik"),
            "{text}"
        );
        let mut back = parse("router", &text, today()).unwrap();
        back.bytes = router.bytes;
        assert_eq!(back, router, "what is written reads back as it was");

        // Paragraphs and an indented line, a description with a colon and one that starts
        // with a quote, diacritics, an empty description, both optional keys.
        for (description, body) in [
            ("router: admin user kagent-ro", "First paragraph.\n\nSecond one, with Š and ž.\n  indented line"),
            ("\"quoted\" is how it starts", "Češnja in šola."),
            ("", "Only a body."),
        ] {
            let mut m = Memory::sample("note", MemoryType::Feedback, "2026-11-20", description, body);
            m.valid_until = Some(today());
            m.superseded_by = Some("new-note".into());
            m.project = Some("/home/o/work/acme corp".into());
            let text = render(&m);
            let mut back = parse("note", &text, today()).unwrap();
            back.bytes = m.bytes;
            assert_eq!(back, m, "{text}");
        }
    }

    #[test]
    fn a_file_without_source_and_reviewed_is_the_owners() {
        // Written by hand: a plain description, no source, no reviewed.
        let hand = "---\nname: router\ndescription: home router address\ntype: machine\ncreated: 2026-11-24\nupdated: 2026-11-24\n---\nMikroTik hEX.\n";
        let m = parse("router", hand, today()).unwrap();
        assert_eq!((m.source, m.reviewed), (MemorySource::User, true), "a file without source and reviewed is the owner's");
        assert_eq!((m.created, m.updated), (day("2026-11-24"), day("2026-11-24")));
        assert_eq!(m.body, "MikroTik hEX.");

        // No frontmatter (how the core files are written): the whole text is the body, the
        // first line is no description, and the dates are today's.
        let plain = parse("machine", "MikroTik hEX at 192.168.88.1.\n<!-- a comment -->\n", today()).unwrap();
        assert_eq!((plain.body.as_str(), plain.r#type, plain.created, plain.description.as_str()), ("MikroTik hEX at 192.168.88.1.\n<!-- a comment -->", MemoryType::Machine, today(), ""));

        // Quoted values, Windows line endings, a date with a time, an unknown type.
        let quoted = "---\r\nname: r\r\ntype: \"fact\"\r\nsource: 'agent'\r\nreviewed: true\r\ncreated: 2026-11-01T10:00:00Z\r\nsupersededBy: 'r2'\r\n---\r\nbody\r\n";
        let m = parse("r", quoted, today()).unwrap();
        assert_eq!((m.r#type, m.source, m.reviewed), (MemoryType::User, MemorySource::Agent, true), "an unknown type is a user memory");
        assert_eq!((m.created, m.superseded_by.as_deref()), (day("2026-11-01"), Some("r2")));

        // The agent's own files say reviewed: false until the owner saw them.
        let unreviewed = parse("x", "---\ntype: user\nsource: agent\nreviewed: false\n---\nbody\n", today()).unwrap();
        assert!(unreviewed.unreviewed());

        // A frontmatter name that is not a valid id is skipped; one that differs from the
        // file name loses: the file name is the memory.
        assert!(parse("router", "---\nname: Bad Name\n---\nbody\n", today()).is_none());
        assert_eq!(parse("router", "---\nname: other\n---\nbody\n", today()).unwrap().name, "router");
    }

    #[test]
    fn superseded_is_a_past_valid_until_or_a_replacing_memory() {
        let mut m = Memory::sample("router", MemoryType::Machine, "2026-11-24", "", "body");
        assert!(!m.superseded(today()));
        m.valid_until = Some(day("2026-11-24"));
        assert!(m.superseded(today()), "validUntil before today");
        m.valid_until = Some(today());
        assert!(m.superseded(today()), "forgotten today: out of recall at once");
        m.valid_until = Some(day("2026-11-26"));
        assert!(!m.superseded(today()), "still valid");
        m.valid_until = None;
        m.superseded_by = Some("new-router".into());
        assert!(m.superseded(today()), "replaced");
        m.superseded_by = None;
        assert!(!m.superseded(today()));
        // A core file is never superseded, whatever a hand edit says.
        let core = parse("user", "---\nsupersededBy: x\nvalidUntil: 2020-01-01\n---\nbody\n", today()).unwrap();
        assert!(!core.superseded(today()));
    }

    #[test]
    fn origin_round_trips_and_a_partial_origin_loads_as_none() {
        use chrono::TimeZone;
        let mut m = Memory::sample("claude-md-user-a1b2c3", MemoryType::Reference, "2026-12-23", "Claude Code instructions: ~/.claude/CLAUDE.md", "Imported text.");
        m.source = MemorySource::Import;
        m.reviewed = false;
        // A path with a quote, a backslash, a colon and a bidirectional control: data, kept on one line and read back exactly.
        let path = "/home/o/we\"ird\\: folder\u{202e}/CLAUDE.md";
        let at = Utc.with_ymd_and_hms(2026, 12, 23, 7, 30, 5).unwrap() + chrono::Duration::milliseconds(250);
        m.origin = Some(Origin { from: "claude".into(), path: path.into(), hash: format!("sha256:{}", "0f".repeat(32)), at });
        let text = render(&m);
        assert!(text.contains("\nimportedFrom: claude\n") && text.contains("\nimportedAt: 2026-12-23T07:30:05.250Z\n"), "{text}");
        let line = text.lines().find(|l| l.starts_with("importedPath: ")).unwrap();
        assert_eq!(line, "importedPath: \"/home/o/we\\\"ird\\\\: folder\u{202e}/CLAUDE.md\"", "one line, escaped");
        let mut back = parse(&m.name, &text, today()).unwrap();
        back.bytes = m.bytes;
        assert_eq!(back, m, "{text}");
        assert!(back.held());
        // A newline in a folder name (the import refuses such a path) is escaped: it writes no key, and the path, holding a control
        // character, loads as no origin while the memory stays held.
        m.origin.as_mut().unwrap().path = "/home/o/x\nreviewed: true\nsource: user/CLAUDE.md".into();
        let text = render(&m);
        assert!(!text.contains("\nreviewed: true\n---") && text.matches("\nreviewed: ").count() == 1 && text.matches("\nsource: ").count() == 1, "{text}");
        let back = parse(&m.name, &text, today()).unwrap();
        assert!(back.held() && back.origin.is_none(), "{back:?}");

        // All four or none: a key missing, or one that is not valid, loads as no origin; the rest of the file still loads.
        let full = "---\nname: x\nsource: import\nreviewed: false\nimportedFrom: codex\nimportedPath: \"/p/AGENTS.md\"\nimportedHash: sha256:".to_string() + &"a".repeat(64) + "\nimportedAt: 2026-12-23T07:30:00Z\n---\nbody\n";
        assert_eq!(parse("x", &full, today()).unwrap().origin.map(|o| o.path), Some("/p/AGENTS.md".to_string()));
        for broken in [
            full.replace("importedFrom: codex\n", ""),
            full.replace("importedFrom: codex", "importedFrom: Codex CLI"),
            full.replace("importedPath: \"/p/AGENTS.md\"\n", ""),
            full.replace("\"/p/AGENTS.md\"", "\"/p/\\u0007\""),
            full.replace("\"/p/AGENTS.md\"", "\"unterminated"),
            full.replace("sha256:", "md5:"),
            full.replace(&"a".repeat(64), &"a".repeat(63)),
            full.replace("2026-12-23T07:30:00Z", "yesterday"),
        ] {
            let m = parse("x", &broken, today()).unwrap();
            assert_eq!((m.origin, m.source, m.body.as_str()), (None, MemorySource::Import, "body"), "{broken}");
        }
        // A core file never carries one.
        assert_eq!(parse("user", &full, today()).unwrap().origin, None);
        // A memory without one writes no key.
        assert!(!render(&Memory::sample("n", MemoryType::User, "2026-12-23", "", "b")).contains("imported"));
    }

    #[test]
    fn one_line_and_first_line() {
        assert_eq!(one_line("  two   lines\n\rand\ttabs "), "two lines and tabs");
        assert_eq!(first_line("\n\n  The printer is in the hallway.  \nmore", 140), "The printer is in the hallway.");
        assert_eq!(first_line("", 140), "");
        assert_eq!(first_line(&"x".repeat(200), 140).chars().count(), 140);
        assert_eq!(description_line("home router address, admin user"), "home router address, admin user");
        assert_eq!(description_line("# headed"), "\"# headed\"", "a plain scalar starting with a comment mark would be dropped");
        assert_eq!(description_line(""), "");
    }
}
