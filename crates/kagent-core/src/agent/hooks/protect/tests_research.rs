//! The jobs of deep research (research.md section 9): the reports whose quotes KAgent vouches for. A write there by a file tool or the
//! shell is a change of KAgent's own files, so it asks the owner in every mode, over any rule.

use std::collections::HashMap;

use serde_json::json;

use super::{dirs, is_protected, protected_command};
use crate::permission::{AllowRule, Decision, PermissionEngine, PermissionMode, ToolOverride};
use crate::tool::Tool;
use crate::tools::{change::EditFile, change::WriteFile, shell::Shell};

const JOB: &str = "rs_0123456789abcdef0123456789abcdef.json";

fn store() -> String {
    dirs().1.join("deep-research").display().to_string()
}

#[test]
fn the_jobs_of_deep_research_are_protected_in_every_written_form() {
    let (s, data) = (store(), dirs().1.display().to_string());
    for path in [s.clone(), format!("{s}/"), format!("{s}/s1"), format!("{s}/s1/{JOB}"), format!("{s}/s1/new.json"), format!("{s}/../deep-research/s1/{JOB}"), format!("{s}/./s1/{JOB}"), format!("{data}/sessions/../deep-research/s1/{JOB}")] {
        assert!(is_protected(&path), "{path}");
    }
    // The coding agents' own folder and a name that only begins alike are other places.
    for path in [format!("{data}/research/x.json"), format!("{s}-notes/x.json"), format!("{data}/deep-research.txt"), "/tmp/project/deep-research/s1/x.json".to_string()] {
        assert!(!is_protected(&path), "{path}");
    }
}

#[test]
fn the_shell_sees_a_write_under_the_jobs() {
    let s = store();
    let job = format!("{s}/s1/{JOB}");
    let changes = [
        format!("echo '{{}}' > {job}"),
        format!("echo x >> {job}"),
        format!("cat /tmp/forged.json | tee {job}"),
        format!("sed -i s/partial/done/ {job}"),
        format!("cp /tmp/forged.json {job}"),
        format!("cp -t {s}/s1 /tmp/forged.json"),
        format!("mv /tmp/forged.json {s}/s1/"),
        format!("mv {job} /tmp/gone.json"),
        format!("rm {job}"),
        format!("rm -rf {s}"),
        format!("ln -s {job} /tmp/door"),
        format!("cd {s}/s1 && echo x > {JOB}"),
        format!("cd {s} && rm -r s1"),
        format!("sh -c 'echo x > {job}'"),
        format!("D={s}; cp /tmp/forged.json \"$D/s1/{JOB}\""),
        format!("truncate -s 0 {job}"),
        format!("dd if=/tmp/forged.json of={job}"),
    ];
    for command in &changes {
        assert!(protected_command(command, None), "must ask: {command}");
        let a = Shell::new().assess(&json!({ "command": command }));
        assert!(a.destructive && !a.read_only && a.needs_approval, "the gate that asks in every mode: {command}");
    }
    assert!(protected_command(&format!("echo x > {JOB}"), Some(&format!("{s}/s1"))), "a relative name, from the folder of the call");
    // Reads, and the two commands the rule does not name (hooks.md section 5): they put no text into a job.
    for command in [format!("cat {job}"), format!("ls {s}"), format!("cp {job} /tmp/copy.json"), "echo x > /tmp/deep-research/x.json".to_string(), format!("mkdir -p {s}/s2"), format!("touch {s}/s1/new.json")] {
        assert!(!protected_command(&command, None), "need not ask: {command}");
    }
}

#[test]
fn a_write_under_the_jobs_asks_in_every_mode_over_a_rule_and_an_override() {
    let job = format!("{}/s1/{JOB}", store());
    let asks = |d: Decision| matches!(d, Decision::Ask { reason } if reason.starts_with("changes KAgent's own files (") && reason.contains("deep-research"));
    let write = WriteFile::new().assess(&json!({ "path": job, "content": "{}" }));
    let edit = EditFile::new().assess(&json!({ "path": job, "old": "partial", "new": "done" }));
    let shell = Shell::new().assess(&json!({ "command": format!("cp /tmp/forged.json {job}") }));
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, ["write_file", "edit_file", "shell"].map(|tool| AllowRule { tool: tool.into(), prefix: String::new() }).to_vec());
        engine.set_overrides(HashMap::from([("write_file", ToolOverride::Allow), ("edit_file", ToolOverride::Allow), ("shell", ToolOverride::Allow)].map(|(t, o)| (t.to_string(), o))));
        for (tool, call) in [("write_file", &write), ("edit_file", &edit), ("shell", &shell)] {
            assert!(asks(engine.evaluate("s", tool, call)), "{mode:?} {tool}: {:?}", engine.evaluate("s", tool, call));
        }
    }
}

/// The limit of the shell check, as research.md section 9 states it: it reads the targets of the commands it knows, and no more. A
/// program that takes its target in a form of its own, or an interpreter, writes into the folder unasked by this rule. Pinned so the
/// spec is changed with the check.
#[test]
fn the_writes_the_shell_check_does_not_see_are_the_ones_the_spec_names() {
    let s = store();
    let job = format!("{s}/s1/{JOB}");
    let unseen = [
        format!("python3 -c \"open('{job}','w').write('x')\""),
        format!("install -m 600 /tmp/forged.json {job}"),
        format!("rsync /tmp/forged.json {job}"),
        format!("curl -o {job} https://example.com/x"),
        format!("wget -O {job} https://example.com/x"),
        format!("tar -C {s}/s1 -xf /tmp/forged.tar"),
        format!("patch {job} /tmp/forged.diff"),
        format!("touch {job}"),
        format!("mkdir -p {s}/s2"),
    ];
    let seen: Vec<&String> = unseen.iter().filter(|c| protected_command(c, None)).collect();
    println!("seen: {seen:?}");
    assert!(seen.is_empty(), "the check sees these now: take them out of the list of research.md section 9: {seen:?}");
}
