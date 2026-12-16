//! What a research run's token may NOT do (agent-integration.md section 2.1, coders.md section 14.4), enforced at the routes: no proposal,
//! apply, undo or list of changes; no call that would raise a card; no path inside a project whose rule restricts what may leave it.
//! Security work: everything this token reads goes to Anthropic.

use std::path::{Path, PathBuf};

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kagent_core::permission::{Decision, Origin};
use kagent_core::protocol::ToolCall;
use kagent_core::tool::CallAssessment;
use serde_json::Value;

use super::door::Caller;
use super::wrap::{AgentError, AgentResult};
use super::AgentApi;

/// The routes that change something or tell what changed: a run token is refused there before anything is read or stored.
pub async fn refuse_run_tokens(req: Request, next: Next) -> Response {
    if req.extensions().get::<Caller>().is_some_and(|c| c.0.run.is_some()) {
        return AgentError::refused("a research run only reads this machine: it cannot propose, apply, undo or list changes").into_response();
    }
    next.run(req).await
}

fn leaves<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| leaves(x, out)),
        Value::Object(m) => m.values().for_each(|x| leaves(x, out)),
        _ => {}
    }
}

/// `path` with the links of its longest existing part resolved (a file that does not exist yet under a link is still under its target).
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&at) {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (at.file_name().map(|n| n.to_os_string()), at.parent().map(Path::to_path_buf)) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The project folder (of `projects`) that a text of the input names a place inside, when that project's rule restricts anything.
pub fn restricted_project(input: &Value, projects: &[PathBuf], restricts: impl Fn(&str) -> bool) -> Option<String> {
    let mut texts = Vec::new();
    leaves(input, &mut texts);
    for text in texts {
        let Some(path) = super::allow::lexical_path(text) else { continue };
        let real = resolved(&path);
        for project in projects {
            let folder = std::fs::canonicalize(project).unwrap_or_else(|_| project.clone());
            if real.starts_with(&folder) && restricts(&folder.to_string_lossy()) {
                return Some(folder.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn projects_of(api: &AgentApi) -> Vec<PathBuf> {
    let roots = api.settings.read().unwrap().desktop_prefs().project_roots;
    kagent_core::tools::xdg::projects(&roots)
}

/// The checks of a research run's call, after the ones of every agent token: the project rule, and that the engine would let the call
/// through without a card (the core refuses it again where the card would be raised: `AgentCaller::no_card`).
pub fn check_call(api: &AgentApi, session: &str, call: &ToolCall, input: &Value, assessment: &CallAssessment) -> AgentResult<()> {
    let restricts = |folder: &str| api.agent.rule_of(folder).is_some();
    if let Some(project) = restricted_project(input, &projects_of(api), restricts) {
        let name = Path::new(&project).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(project);
        return Err(AgentError::refused(format!("project {name} has a rule about where its content may go: a research run, whose reads go to Anthropic, never reads it")));
    }
    match api.agent.permissions().evaluate_from(session, &call.name, assessment, Origin::Agent) {
        Decision::Allow { .. } => Ok(()),
        Decision::Ask { reason } | Decision::Deny { reason } => Err(AgentError::refused(format!("a research run raises no card: this call would need the owner ({reason})"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_path_inside_a_restricted_project_is_found_however_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (acme, open) = (dir.path().join("acme"), dir.path().join("open"));
        std::fs::create_dir_all(acme.join("src")).unwrap();
        std::fs::create_dir_all(&open).unwrap();
        let projects = vec![acme.clone(), open.clone()];
        let acme_real = std::fs::canonicalize(&acme).unwrap().to_string_lossy().to_string();
        let restricts = |f: &str| f == acme_real;
        let inside = format!("{}/src/../src/main.rs", acme.display());
        assert_eq!(restricted_project(&json!({"path": inside}), &projects, restricts).as_deref(), Some(acme_real.as_str()));
        assert!(restricted_project(&json!({"pattern": "x", "paths": [acme.display().to_string()]}), &projects, restricts).is_some(), "nested, the folder itself");
        std::os::unix::fs::symlink(acme.join("src"), dir.path().join("link")).unwrap();
        assert!(restricted_project(&json!({"path": dir.path().join("link/main.rs").display().to_string()}), &projects, restricts).is_some(), "a link into it");
        for ok in [open.join("a").display().to_string(), "/var/log/syslog".into(), "plain words".into(), format!("{}x/a", acme.display())] {
            assert!(restricted_project(&json!({"path": ok}), &projects, restricts).is_none(), "{ok}");
        }
    }
}
