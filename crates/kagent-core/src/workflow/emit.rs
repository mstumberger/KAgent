//! A definition as the YAML subset of `yaml.rs` (workflows.md section 12.2): the file the owner's form writes. Every text is
//! double quoted and escaped, so what is read back is what was written; the caller still reads the text back and compares.

use super::definition::{Definition, ForEach, Gate, Kind, Role, Step};

/// The text of a file for `def`. `Err` for a text with a character the subset cannot carry (a control character other than a line
/// feed or a tab).
pub fn to_yaml(def: &Definition) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("name: {}\n", quote("name", &def.name)?));
    out.push_str(&format!("description: {}\n", quote("description", &def.description)?));
    out.push_str(&team(&def.team)?);
    out.push_str("steps:\n");
    for (i, s) in def.steps.iter().enumerate() {
        out.push_str(&step(s, i)?);
    }
    out.push_str(&budget(&def.budget));
    if !def.checks.is_empty() {
        out.push_str("checks:\n");
        for (i, c) in def.checks.iter().enumerate() {
            out.push_str(&check(c, i)?);
        }
    }
    Ok(out)
}

/// The roster of workflows.md section 26.1, every text double quoted.
fn team(members: &[super::team::Member]) -> Result<String, String> {
    if members.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from("team:\n");
    for (i, m) in members.iter().enumerate() {
        let at = |f: &str| format!("team[{i}].{f}");
        out.push_str(&format!("  - name: {}\n    worker: {{kind: {}, profile: {}}}\n", quote(&at("name"), &m.name)?, kind_word(m.worker.kind), quote(&at("worker.profile"), &m.worker.profile)?));
        if let Some(model) = &m.model {
            out.push_str(&format!("    model: {}\n", quote(&at("model"), model)?));
        }
        out.push_str(&format!("    good_for: {}\n", quote(&at("good_for"), &m.good_for)?));
        if let Some(l) = m.limit {
            out.push_str(&format!("    limit: {l}\n"));
        }
    }
    Ok(out)
}

fn limits(l: &super::budget::Limits) -> String {
    let parts: Vec<String> = [("requests", l.requests), ("tokens", l.tokens), ("minutes", l.minutes)].iter().filter_map(|(k, v)| v.map(|v| format!("{k}: {v}"))).collect();
    format!("{{{}}}", parts.join(", "))
}

/// The `budget` of section 17.2; numbers only.
fn budget(b: &super::budget::Budget) -> String {
    if b.is_empty() {
        return String::new();
    }
    let mut out = String::from("budget:\n");
    if !b.run.is_none() {
        out.push_str(&format!("  run: {}\n", limits(&b.run)));
    }
    if !b.task.is_none() {
        out.push_str(&format!("  task: {}\n", limits(&b.task)));
    }
    if !b.stall.is_none() {
        let parts: Vec<String> = [("minutes", b.stall.minutes), ("requests", b.stall.requests), ("repeats", b.stall.repeats)].iter().filter_map(|(k, v)| v.map(|v| format!("{k}: {v}"))).collect();
        out.push_str(&format!("  stall: {{{}}}\n", parts.join(", ")));
    }
    out
}

/// One check of section 16.2, every text double quoted.
fn check(c: &super::checks::CheckCommand, i: usize) -> Result<String, String> {
    let at = |f: &str| format!("checks[{i}].{f}");
    let list = |f: &str, items: &[String]| -> Result<String, String> { Ok(items.iter().map(|a| quote(&at(f), a)).collect::<Result<Vec<_>, _>>()?.join(", ")) };
    let mut out = format!("  - name: {}\n    argv: [{}]\n", quote(&at("name"), &c.name)?, list("argv", &c.argv)?);
    if let Some(cwd) = &c.cwd {
        out.push_str(&format!("    cwd: {}\n", quote(&at("cwd"), cwd)?));
    }
    out.push_str(&format!("    timeout: {}\n", c.timeout));
    if !c.required {
        out.push_str("    required: false\n");
    }
    if !c.env.is_empty() {
        out.push_str(&format!("    env: [{}]\n", list("env", &c.env)?));
    }
    Ok(out)
}

/// A definition from the JSON of the form: the same shape and the same sentences as a file (`steps[1]: unknown field ...`), then `check`.
pub fn from_json(value: &serde_json::Value, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<Definition, String> {
    let object = value.as_object().ok_or("the definition must be an object {name, description, steps}")?;
    for key in object.keys() {
        if !matches!(key.as_str(), "name" | "description" | "steps" | "checks" | "budget" | "team") {
            return Err(format!("unknown field `{key}`, expected one of `name`, `description`, `steps`, `checks`, `budget`, `team`"));
        }
    }
    let text = |key: &str| object.get(key).and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| format!("{key}: a text is needed"));
    let raw = object.get("steps").and_then(|v| v.as_array()).ok_or("steps: a list of steps is needed")?;
    let mut steps = Vec::new();
    for (i, step) in raw.iter().enumerate() {
        steps.push(serde_json::from_value::<Step>(step.clone()).map_err(|e| format!("steps[{i}]: {e}"))?);
    }
    let checks = match object.get("checks") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(v) => super::definition::parse_checks(v.as_array().cloned().ok_or("checks: a list of checks is needed")?)?,
    };
    let budget = super::definition::parse_budget(object.get("budget").cloned())?;
    let team = match object.get("team") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(v) => super::team::parse_team(v.as_array().cloned().ok_or("team: a list of members is needed")?)?,
    };
    let def = Definition { name: text("name")?, description: text("description")?, steps, checks, budget, team, per_node: false };
    def.check(known_profile)?;
    Ok(def)
}

pub(super) fn quote(field: &str, text: &str) -> Result<String, String> {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => return Err(format!("{field}: a control character (U+{:04X}) cannot be written to a file", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Subagent => "subagent",
        Kind::Coder => "coder",
    }
}

fn step(s: &Step, i: usize) -> Result<String, String> {
    let at = |f: &str| format!("steps[{i}].{f}");
    let mut out = format!("  - id: {}\n    role: {}\n", quote(&at("id"), &s.id)?, s.role.word());
    if let Some(w) = &s.worker {
        out.push_str(&format!("    worker: {{kind: {}, profile: {}}}\n", kind_word(w.kind), quote(&at("worker.profile"), &w.profile)?));
    }
    if let Some(m) = &s.model {
        out.push_str(&format!("    model: {}\n", quote(&at("model"), m)?));
    }
    if let Some(Gate::Owner) = s.gate {
        out.push_str("    gate: owner\n");
    }
    if let Some(ForEach::Task) = s.for_each {
        out.push_str("    for_each: task\n");
    }
    if let Some(p) = s.parallel {
        out.push_str(&format!("    parallel: {p}\n"));
    }
    if let Some(o) = &s.on_changes {
        out.push_str(&format!("    on_changes: {{back_to: {}, max_rounds: {}, then: owner}}\n", quote(&at("on_changes.back_to"), &o.back_to)?, o.max_rounds));
    }
    if let Some(d) = s.r#do {
        out.push_str(&format!("    do: {}\n", d.word()));
    }
    if let Some(r) = &s.remote {
        out.push_str(&format!("    remote: {}\n", quote(&at("remote"), r)?));
    }
    if let Some(o) = &s.output {
        out.push_str(&format!("    output: {}\n", quote(&at("output"), o)?));
    }
    if let Some(o) = &s.isolation {
        out.push_str(&format!("    isolation: {}\n", quote(&at("isolation"), o)?));
    }
    if !s.budget.is_none() {
        out.push_str(&format!("    budget: {}\n", limits(&s.budget)));
    }
    if let Some(w) = &s.write_set {
        out.push_str(&format!("    write_set: {}\n", quote(&at("write_set"), w)?));
    }
    if let Some(c) = s.commit {
        out.push_str(&format!("    commit: {c}\n"));
    }
    if !s.protect.is_empty() {
        let list = s.protect.iter().enumerate().map(|(n, p)| quote(&at(&format!("protect[{n}]")), p)).collect::<Result<Vec<_>, _>>()?;
        out.push_str(&format!("    protect: [{}]\n", list.join(", ")));
    }
    if let Some(h) = &s.hard {
        let model = match &h.model {
            Some(m) => format!(", model: {}", quote(&at("hard.model"), m)?),
            None => String::new(),
        };
        out.push_str(&format!("    hard: {{worker: {{kind: {}, profile: {}}}{model}}}\n", kind_word(h.worker.kind), quote(&at("hard.worker.profile"), &h.worker.profile)?));
    }
    debug_assert!(s.role != Role::Orchestrator || s.worker.is_none());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::shipped;

    fn known(_: Kind, _: &str) -> bool {
        true
    }

    #[test]
    fn every_shipped_definition_round_trips() {
        for d in shipped::all(&known) {
            let text = to_yaml(&d).unwrap();
            assert_eq!(Definition::parse(&text, &d.name, &known).unwrap(), d, "{}:\n{text}", d.name);
        }
        assert_eq!(shipped::all(&known).len(), 7);
    }

    #[test]
    fn a_hostile_text_is_carried_not_interpreted() {
        let mut d = shipped::all(&known).remove(0);
        for text in ["a: b # not a comment", "- [x, {y}] \"quoted\" 'single' \\ back", "line one\nline two\ttab", "true", "123", "~", "---", "&anchor *alias !tag", "ends with colon:", "Ünïcode ✓ and 日本語", "{kind: coder}"] {
            d.description = text.to_string();
            d.steps[0].model = Some(format!("p::{text}"));
            let back = Definition::parse(&to_yaml(&d).unwrap(), &d.name, &known).unwrap();
            assert_eq!((&back.description, &back.steps[0].model), (&d.description, &d.steps[0].model), "{text}");
        }
    }

    #[test]
    fn the_json_of_a_form_is_read_with_the_sentences_of_a_file() {
        let d = shipped::all(&known).remove(0);
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(from_json(&json, &known).unwrap(), d);
        let mut bad = json.clone();
        bad["steps"][0]["colour"] = "red".into();
        assert!(from_json(&bad, &known).unwrap_err().starts_with("steps[0]: unknown field `colour`"));
        let mut bad = json.clone();
        bad["extra"] = 1.into();
        assert!(from_json(&bad, &known).unwrap_err().starts_with("unknown field `extra`"));
        assert_eq!(from_json(&serde_json::json!({"name": "x", "description": "d"}), &known).unwrap_err(), "steps: a list of steps is needed");
        assert!(from_json(&serde_json::json!([]), &known).is_err());
        let mut bad = json;
        bad["steps"][1]["parallel"] = 12.into();
        assert!(from_json(&bad, &known).unwrap_err().contains("parallel: 1 to 8, not 12"));
    }

    #[test]
    fn the_protected_paths_of_the_implementer_round_trip() {
        let mut d = shipped::all(&known).into_iter().find(|d| d.name == "plan-implement-review").unwrap();
        assert!(!to_yaml(&d).unwrap().contains("protect"), "absent when there is none");
        let step = d.steps.iter_mut().find(|s| s.role == Role::Implementer).unwrap();
        step.protect = vec!["scripts/gate.sh".into(), "tests/fixtures/**".into(), ".env".into(), "a, \"b\" #c".into()];
        let text = to_yaml(&d).unwrap();
        assert_eq!(Definition::parse(&text, &d.name, &known).unwrap(), d, "{text}");
        assert_eq!(from_json(&serde_json::to_value(&d).unwrap(), &known).unwrap(), d);
    }

    #[test]
    fn a_control_character_is_refused_with_its_field() {
        let mut d = shipped::all(&known).remove(0);
        d.description = "bell\u{7}".into();
        assert!(to_yaml(&d).unwrap_err().starts_with("description: a control character (U+0007)"));
        d.description = "ok".into();
        d.steps[0].id = "a\rb".into();
        assert!(to_yaml(&d).unwrap_err().starts_with("steps[0].id"));
    }
}
