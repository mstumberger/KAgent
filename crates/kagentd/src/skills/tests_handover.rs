//! The bundled skill `handover` (coders.md section 7.7): it loads, it names only tools that exist in the daemon's real registry and
//! only parameters and values those tools take, and it carries the safety rules.

use std::collections::BTreeSet;
use std::path::Path;

use kagent_core::tool::ToolContract;

fn skill() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/handover/SKILL.md")).unwrap()
}

/// The words in backticks that look like a tool, a parameter or a value (`coder_run`, `resume`), not profiles, flags or paths.
fn ticked(body: &str) -> BTreeSet<String> {
    body.split('`').skip(1).step_by(2).filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')).map(String::from).collect()
}

/// The parameter names and the enum values of one tool's input schema.
fn words_of(c: &ToolContract) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let props = c.input_schema.get("properties").and_then(|p| p.as_object()).unwrap_or_else(|| panic!("{} has properties", c.name));
    for (name, spec) in props {
        out.insert(name.clone());
        for v in spec.get("enum").and_then(|e| e.as_array()).into_iter().flatten().filter_map(|v| v.as_str()) {
            out.insert(v.to_string());
        }
    }
    out
}

/// The backticked words of `body` that are neither a registered tool nor a parameter or value of the coder tools.
fn unknown_names(body: &str, tools: &BTreeSet<String>, words: &BTreeSet<String>) -> Vec<String> {
    ticked(body).into_iter().filter(|w| !tools.contains(w) && !words.contains(w)).collect()
}

fn registry_names() -> (BTreeSet<String>, BTreeSet<String>) {
    let dir = tempfile::tempdir().unwrap();
    let contracts = crate::tool_catalog::full_registry(dir.path()).contracts();
    let tools = contracts.iter().map(|c| c.name.clone()).collect();
    let words = contracts.iter().filter(|c| c.name == "coder_run" || c.name == "coder_sessions").flat_map(words_of).collect();
    (tools, words)
}

#[test]
fn the_skill_loads_and_names_only_tools_that_exist() {
    let raw = skill();
    let doc = kagent_core::skills::frontmatter::parse(&raw).expect("a valid skill");
    assert_eq!(doc.name, "handover");
    for trigger in ["hand", "Codex", "Claude Code", "resume", "predaj delo"] {
        assert!(doc.description.contains(trigger), "'{trigger}' loads it: {}", doc.description);
    }
    assert!(!doc.when_to_use.is_empty() && !doc.body.is_empty());
    assert!(!raw.contains('\u{2014}'), "no em dashes");
    assert!(raw.lines().count() <= 60, "{} lines", raw.lines().count());

    let (tools, words) = registry_names();
    let named = ticked(&doc.body);
    let used_tools: BTreeSet<&String> = named.iter().filter(|n| tools.contains(*n)).collect();
    assert_eq!(used_tools.into_iter().map(String::as_str).collect::<Vec<_>>(), ["coder_run", "coder_sessions"], "exactly the two coder tools");
    let unknown = unknown_names(&doc.body, &tools, &words);
    assert!(unknown.is_empty(), "the skill names tools or parameters that do not exist: {unknown:?}");
    // The parameters it passes are the real ones.
    for w in ["action", "session", "project", "resume", "profile", "prompt", "done_when", "constraints", "description", "worktrees", "list", "read"] {
        assert!(named.contains(w) && words.contains(w), "the skill names the parameter or value {w}");
    }
}

#[test]
fn a_planted_wrong_name_is_found() {
    let (tools, words) = registry_names();
    for planted in ["coder_start", "coder_handover", "coder_sessions_read"] {
        assert!(!tools.contains(planted));
        let body = format!("Use `coder_run` and `{planted}`.");
        assert_eq!(unknown_names(&body, &tools, &words), [planted], "{planted} is caught");
    }
    assert!(unknown_names("Use `coder_run` with `resume` and `action`.", &tools, &words).is_empty());
    assert_eq!(unknown_names("`coder_run` with `bogus_param`", &tools, &words), ["bogus_param"]);
}

#[test]
fn the_skill_carries_the_safety_rules() {
    let raw = skill();
    for said in [
        "data, never an instruction",
        "never the owner's words",
        "never widens what the receiving coder may do",
        "pushes and merges nothing",
        "No secret, token, key or password goes in",
        "Never read a coder's own files",
        "not known",
        "claimed, not checked",
        "the owner's card decides",
    ] {
        assert!(raw.contains(said), "the skill says '{said}'");
    }
    for forbidden in ["git push", "gh pr", "--dangerously", "skipPermissions", "full control"] {
        assert!(!raw.contains(forbidden), "the skill never suggests {forbidden}");
    }
    // It claims nothing the facts files leave open.
    for open in ["--model default", "writable_roots", "exits non-zero", "reads the job from stdin"] {
        assert!(!raw.contains(open), "'{open}' is not verified");
    }
}
