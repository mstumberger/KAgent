//! The push and pull request steps in a definition (workflows.md section 30.4): where they may stand, the `remote` name, and the
//! check against `workflows.push.enabled` that the daemon runs when a definition is listed, saved or started.

use super::definition::{Definition, Do, Step};
use super::push_names::{remote_problem, PushPolicy, DEFAULT_REMOTE};

/// The rules of one step that concern the push (called from `Definition::check_step`).
pub(super) fn check_step(def: &Definition, s: &Step, at: &str) -> Result<(), String> {
    if s.remote.is_some() && s.r#do != Some(Do::Push) {
        return Err(format!("{at}.remote: only a `do: push` step names a remote"));
    }
    if let Some(r) = &s.remote {
        if let Some(why) = remote_problem(r) {
            return Err(format!("{at}.{why}"));
        }
    }
    if !matches!(s.r#do, Some(Do::Push | Do::PullRequest)) {
        return Ok(());
    }
    let d = s.r#do.map(Do::word).unwrap_or_default();
    if !def.isolated() {
        return Err(format!("{at}.do: `{d}` needs an implementer step with `isolation: worktree`: it pushes a task's branch"));
    }
    if s.r#do == Some(Do::PullRequest) && def.doing(Do::Push).is_none() {
        return Err(format!("{at}.do: `pull_request` needs a `do: push` step before it"));
    }
    Ok(())
}

/// The remote a definition's push step names (default `origin`), or `None` when it has no push step.
pub fn remote_of(def: &Definition) -> Option<String> {
    def.doing(Do::Push).map(|s| s.remote.clone().unwrap_or_else(|| DEFAULT_REMOTE.into()))
}

/// Why `def` cannot be used with the owner's `policy` (section 30.3): a push or pull request step while pushing is off.
pub fn setting_problem(def: &Definition, policy: &PushPolicy) -> Option<String> {
    if policy.enabled {
        return None;
    }
    def.steps.iter().enumerate().find(|(_, s)| matches!(s.r#do, Some(Do::Push | Do::PullRequest))).map(|(i, s)| {
        format!("steps[{i}].do: {} needs Settings -> Workflows -> Publishing (workflows.push.enabled), which is off", s.r#do.map(Do::word).unwrap_or_default())
    })
}

#[cfg(test)]
mod tests {
    use super::super::definition::Kind;
    use super::*;

    fn known(_: Kind, _: &str) -> bool {
        true
    }

    const BASE: &str = "name: p\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n";
    const PUSH: &str = "  - id: push\n    role: orchestrator\n    do: push\n";
    const PR: &str = "  - id: pr\n    role: orchestrator\n    do: pull_request\n";
    const WRAP: &str = "  - id: wrap\n    role: orchestrator\n    do: summary\n";

    fn parse(text: &str) -> Result<Definition, String> {
        Definition::parse(text, "p", &known)
    }

    #[test]
    fn push_pull_request_and_summary_stand_in_that_order() {
        let d = parse(&format!("{BASE}{PUSH}{PR}{WRAP}")).unwrap();
        assert_eq!(remote_of(&d).as_deref(), Some("origin"));
        assert!(parse(&format!("{BASE}{PR}{PUSH}{WRAP}")).unwrap_err().contains("the order is"));
        assert!(parse(&format!("{BASE}{WRAP}{PUSH}")).unwrap_err().contains("the order is"));
        assert!(parse(&format!("{BASE}{PR}{WRAP}")).unwrap_err().contains("needs a `do: push` step before it"));
        assert!(parse(&format!("{BASE}{PUSH}{}", PUSH.replace("id: push", "id: push2"))).unwrap_err().contains("a second orchestrator step"));
        let shared = parse(&format!("{}{PUSH}", BASE.replace("    isolation: worktree\n", ""))).unwrap_err();
        assert!(shared.contains("needs an implementer step with `isolation: worktree`"), "{shared}");
    }

    #[test]
    fn the_remote_is_a_name_and_only_on_the_push_step() {
        let named = parse(&format!("{BASE}{PUSH}    remote: upstream\n")).unwrap();
        assert_eq!(remote_of(&named).as_deref(), Some("upstream"));
        for bad in ["\"--receive-pack=evil\"", "\"https://evil.example/x.git\"", "/tmp/bare", "\"-o\"", "\"a b\""] {
            let e = parse(&format!("{BASE}{PUSH}    remote: {bad}\n")).unwrap_err();
            assert!(e.starts_with("steps[2].remote:"), "{bad}: {e}");
        }
        assert!(parse(&format!("{BASE}{WRAP}    remote: origin\n")).unwrap_err().contains("only a `do: push` step names a remote"));
        // There is no field for a branch, a URL or a ref.
        for field in ["branch: main", "url: https://x/y", "ref: refs/heads/main", "force: true"] {
            assert!(parse(&format!("{BASE}{PUSH}    {field}\n")).unwrap_err().contains("unknown field"), "{field}");
        }
    }

    #[test]
    fn with_pushing_off_a_push_or_pull_request_step_is_not_valid() {
        let d = parse(&format!("{BASE}{PUSH}{PR}{WRAP}")).unwrap();
        let off = PushPolicy::default();
        assert_eq!(setting_problem(&d, &off).unwrap(), "steps[2].do: push needs Settings -> Workflows -> Publishing (workflows.push.enabled), which is off");
        assert!(setting_problem(&d, &PushPolicy { enabled: true, ..off.clone() }).is_none());
        assert!(setting_problem(&parse(&format!("{BASE}{WRAP}")).unwrap(), &off).is_none(), "a definition without one is not touched");
    }
}
