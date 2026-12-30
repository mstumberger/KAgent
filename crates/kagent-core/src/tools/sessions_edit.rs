//! The changing actions of the `sessions` tool: `archive` and `move` (docs/specs/tools.md section 15, shell.md section 5.1). They go through the
//! agent, as the sidebar's calls do (`Agent::set_archived`, `Agent::set_project`), so the windows hear the change. There is no delete here and no
//! unarchive: those stay the owner's. A refusal is a sentence and changes nothing.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

use serde_json::Value;

use crate::agent::Agent;
use crate::session::{SessionMeta, SessionOrigin};
use crate::tool::ToolOutput;

/// The handle to the agent the daemon gives the tool after both exist (the same kind as the todo tools' `TodoAccess`).
#[derive(Clone, Default)]
pub struct SessionsAccess(Arc<OnceLock<Weak<Agent>>>);

impl SessionsAccess {
    /// The agent whose conversations the tool changes. The first one stays.
    pub fn attach(&self, agent: &Arc<Agent>) {
        let _ = self.0.set(Arc::downgrade(agent));
    }

    fn agent(&self) -> Option<Arc<Agent>> {
        self.0.get().and_then(Weak::upgrade)
    }
}

/// A folder a conversation may be attached to: the canonical path, or the sentence that refuses it. The rule of `PUT /api/sessions/:id/project`
/// (the daemon's `project_api::check` is this): absolute or `~/...`, a directory, and not KAgent's own `<config>` or `<data>` or inside them.
pub async fn check_folder(path: &str, own: (PathBuf, PathBuf)) -> Result<PathBuf, String> {
    if !path.starts_with('/') && !path.starts_with("~/") {
        return Err("path must be absolute, or start with ~/".into());
    }
    let given = super::xdg::expand(path);
    let not_dir = || format!("not a directory: {path}");
    if !tokio::fs::metadata(&given).await.is_ok_and(|m| m.is_dir()) {
        return Err(not_dir());
    }
    let canonical = tokio::fs::canonicalize(&given).await.map_err(|_| not_dir())?;
    for own in [own.0, own.1] {
        let own = std::fs::canonicalize(&own).unwrap_or(own);
        if canonical.starts_with(&own) {
            return Err(format!("{path} is KAgent's own folder (<config> or <data>): a conversation cannot be attached to it"));
        }
    }
    Ok(canonical)
}

/// The conversation `wanted` names: its id, or the start of one that is unique. A sentence when there is none or more than one.
async fn find(agent: &Agent, wanted: &str, listed: &[SessionMeta]) -> Result<SessionMeta, String> {
    if let Ok(meta) = agent.store().meta(wanted).await {
        return Ok(meta);
    }
    let mut hits = listed.iter().filter(|m| m.id.starts_with(wanted));
    match (hits.next(), hits.next()) {
        (Some(m), None) => Ok(m.clone()),
        (Some(_), Some(_)) => Err(format!("{wanted} starts more than one session: give more of its id (see sessions list)")),
        _ => Err(format!("no session {wanted} (see sessions list)")),
    }
}

/// The title and id of a conversation, for a sentence.
fn name_of(meta: &SessionMeta) -> String {
    format!("\"{}\" ({})", meta.title, meta.id)
}

/// `archive` or `move` on the conversation `input.session`; the answer is what happened or why not.
pub async fn change(access: &SessionsAccess, action: &str, input: &Value, listed: &[SessionMeta]) -> anyhow::Result<ToolOutput> {
    let Some(agent) = access.agent() else {
        return Ok(ToolOutput::error("the conversations cannot be changed here: the agent is not attached"));
    };
    let Some(wanted) = input.get("session").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(ToolOutput::error(format!("{action} needs `session`: the id of another conversation (see sessions list); it never defaults to this one, which is running")));
    };
    let meta = match find(&agent, wanted, listed).await {
        Ok(m) => m,
        Err(sentence) => return Ok(ToolOutput::error(sentence)),
    };
    if !matches!(meta.origin, SessionOrigin::Chat | SessionOrigin::Voice) {
        return Ok(ToolOutput::error(format!(
            "{} is not one of the owner's own conversations (a task, an alert, Telegram, a subagent or a run started it): the agent does not change it",
            name_of(&meta)
        )));
    }
    if agent.family_running(&meta.id).await? {
        return Ok(ToolOutput::error(format!("{} is running: stop it first", name_of(&meta))));
    }
    if action == "archive" {
        if meta.archived {
            return Ok(ToolOutput::error(format!("{} is already archived", name_of(&meta))));
        }
        agent.set_archived(&meta.id, true).await?;
        return Ok(ToolOutput::ok(format!("archived {} (the owner can bring it back from the sidebar)", name_of(&meta))));
    }
    // move
    if meta.archived {
        return Ok(ToolOutput::error(format!("{} is archived: the owner brings it back first", name_of(&meta))));
    }
    let Some(path) = input.get("path") else {
        return Ok(ToolOutput::error("move needs `path`: a folder, or an empty string to take the conversation out of its project"));
    };
    let target = match path {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => match check_folder(s.trim(), crate::agent::hooks::protect::dirs()).await {
            Ok(p) => Some(p.to_string_lossy().to_string()),
            Err(sentence) => return Ok(ToolOutput::error(sentence)),
        },
        _ => return Ok(ToolOutput::error("`path` is a folder (a string), or empty for none")),
    };
    // A provider rule (routes.md section 12.3): the agent does not take a conversation out from under its project's rule.
    if let Some(words) = meta.project.as_deref().and_then(|p| agent.rule_of(p)) {
        return Ok(ToolOutput::error(format!("{} is under the provider rule of {words}: the owner moves it on the sidebar", name_of(&meta))));
    }
    if meta.project == target {
        return Ok(ToolOutput::error(match &target {
            Some(p) => format!("{} is already in {p}", name_of(&meta)),
            None => format!("{} has no project already", name_of(&meta)),
        }));
    }
    agent.set_project(&meta.id, target.clone()).await?;
    Ok(ToolOutput::ok(match target {
        Some(p) => format!("moved {} to {p}: its next turn works there", name_of(&meta)),
        None => format!("took {} out of its project", name_of(&meta)),
    }))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use async_trait::async_trait;
    use serde_json::json;
    use tokio::sync::{broadcast, mpsc};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::{AgentConfig, AgentDeps};
    use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
    use crate::permission::{PermissionBroker, PermissionEngine, PermissionMode};
    use crate::protocol::{AgentEvent, Via};
    use crate::session::SessionStore;
    use crate::tool::{Tool, ToolContext};
    use crate::tools::sessions::Sessions;

    /// A model that never answers until its turn is cancelled: a turn that stays running.
    struct Hang;

    #[async_trait]
    impl ModelClient for Hang {
        async fn complete(&self, _request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
            cancel.cancelled().await;
            anyhow::bail!("cancelled")
        }
    }

    struct Rig {
        agent: Arc<Agent>,
        tool: Sessions,
        events: broadcast::Receiver<AgentEvent>,
        folder: tempfile::TempDir,
        _dir: tempfile::TempDir,
    }

    async fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let (events, rx) = broadcast::channel(64);
        let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: None,
            model: Arc::new(Hang),
            tools: Arc::new(crate::tool::ToolRegistry::new()),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
            broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
            store: SessionStore::new(&sessions).unwrap(),
            events,
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        let access = SessionsAccess::default();
        access.attach(&agent);
        let tool = Sessions::new(sessions).unwrap().with_access(access);
        Rig { agent, tool, events: rx, folder: tempfile::tempdir().unwrap(), _dir: dir }
    }

    impl Rig {
        async fn run(&self, input: Value) -> ToolOutput {
            self.tool.call(input, ToolContext::standalone(Duration::from_secs(5), 100_000)).await.unwrap()
        }

        async fn session(&self, title: &str, origin: SessionOrigin, parent: Option<&str>) -> String {
            self.agent.store().create_with(title, origin, parent.map(String::from)).await.unwrap().id
        }

        async fn meta(&mut self, id: &str) -> SessionMeta {
            self.agent.store().meta(id).await.unwrap()
        }

        /// The `sessionMetaChanged` events since the last call.
        fn changes(&mut self) -> usize {
            let mut n = 0;
            while let Ok(ev) = self.events.try_recv() {
                if matches!(ev, AgentEvent::SessionMetaChanged { .. }) {
                    n += 1;
                }
            }
            n
        }

        /// Start a turn in `id` that stays running (the handle must stay alive).
        async fn start(&self, id: &str) -> impl Sized {
            let turn = self.agent.send_with(id, "hello".into(), Via::Text, Default::default()).await.unwrap();
            for _ in 0..100 {
                if self.agent.is_running(id).await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(self.agent.is_running(id).await);
            turn
        }
    }

    fn refused(out: &ToolOutput, sentence: &str) {
        assert!(out.is_error && out.content.contains(sentence), "wanted a refusal with '{sentence}', got {} {:?}", out.is_error, out.content);
    }

    #[tokio::test]
    async fn archive_puts_another_conversation_away_and_the_windows_hear_it_once() {
        let mut r = rig().await;
        let id = r.session("Old chat", SessionOrigin::Chat, None).await;
        let out = r.run(json!({"action": "archive", "session": id})).await;
        assert!(!out.is_error && out.content.starts_with("archived \"Old chat\""), "{}", out.content);
        assert!(r.meta(&id).await.archived, "stored");
        assert_eq!(r.changes(), 1, "one sessionMetaChanged");
        refused(&r.run(json!({"action": "archive", "session": id})).await, "is already archived");
        assert_eq!(r.changes(), 0);
        // An id's start is enough while it is unique; a voice conversation is the owner's own too.
        let voice = r.session("Spoken", SessionOrigin::Voice, None).await;
        let out = r.run(json!({"action": "archive", "session": &voice[..8]})).await;
        assert!(!out.is_error && r.meta(&voice).await.archived, "{}", out.content);
    }

    #[tokio::test]
    async fn move_sets_the_folder_or_takes_it_away_with_the_refusals_of_the_route() {
        let mut r = rig().await;
        let id = r.session("Chat", SessionOrigin::Chat, None).await;
        let folder = std::fs::canonicalize(r.folder.path()).unwrap().to_string_lossy().to_string();
        let out = r.run(json!({"action": "move", "session": id, "path": folder})).await;
        assert!(!out.is_error && out.content.contains(&folder), "{}", out.content);
        assert_eq!(r.meta(&id).await.project.as_deref(), Some(folder.as_str()));
        assert_eq!(r.changes(), 1);
        refused(&r.run(json!({"action": "move", "session": id, "path": folder})).await, "is already in");
        for (path, sentence) in [(json!("relative/dir"), "path must be absolute"), (json!("/no/such/folder/anywhere"), "not a directory: /no/such/folder/anywhere"), (json!(7), "`path` is a folder")] {
            refused(&r.run(json!({"action": "move", "session": id, "path": path})).await, sentence);
        }
        refused(&r.run(json!({"action": "move", "session": id})).await, "move needs `path`");
        assert_eq!(r.meta(&id).await.project.as_deref(), Some(folder.as_str()), "the refusals changed nothing");
        assert_eq!(r.changes(), 0);
        let out = r.run(json!({"action": "move", "session": id, "path": ""})).await;
        assert!(!out.is_error && out.content.starts_with("took "), "{}", out.content);
        assert_eq!(r.meta(&id).await.project, None);
        refused(&r.run(json!({"action": "move", "session": id, "path": null})).await, "has no project already");
        // An archived conversation stays where it is, as in the sidebar's menu.
        r.agent.set_archived(&id, true).await.unwrap();
        refused(&r.run(json!({"action": "move", "session": id, "path": folder})).await, "is archived");
    }

    /// routes.md section 12.3: a conversation under a provider rule is moved by the owner only.
    struct LocalOnly(String);
    impl crate::agent::project_rules::ProjectRules for LocalOnly {
        fn model(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn coder(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn restricts(&self, project: &str) -> Option<String> {
            project.starts_with(&self.0).then(|| "project acme allows only local providers".to_string())
        }
    }

    #[tokio::test]
    async fn the_agent_does_not_take_a_conversation_out_from_under_its_projects_rule() {
        let mut r = rig().await;
        let folder = std::fs::canonicalize(r.folder.path()).unwrap().to_string_lossy().to_string();
        r.agent.set_project_rules(Arc::new(LocalOnly(folder.clone())));
        let id = r.session("Chat", SessionOrigin::Chat, None).await;
        // Into the project: allowed (it only narrows where the conversation's requests go).
        assert!(!r.run(json!({"action": "move", "session": id, "path": folder})).await.is_error);
        let other = tempfile::tempdir().unwrap();
        for path in [json!(""), json!(other.path().to_string_lossy())] {
            refused(&r.run(json!({"action": "move", "session": id, "path": path})).await, "is under the provider rule of project acme allows only local providers: the owner moves it on the sidebar");
        }
        assert_eq!(r.meta(&id).await.project.as_deref(), Some(folder.as_str()), "still in the project");
        // The owner can.
        r.agent.set_project(&id, None).await.unwrap();
        assert_eq!(r.meta(&id).await.project, None);
    }

    #[tokio::test]
    async fn kagents_own_folders_are_not_a_project() {
        let r = rig().await;
        let (config, data) = (r.folder.path().join("config"), r.folder.path().join("data"));
        std::fs::create_dir_all(data.join("sessions")).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        for inside in [config.clone(), data.join("sessions")] {
            let e = check_folder(&inside.to_string_lossy(), (config.clone(), data.clone())).await.unwrap_err();
            assert!(e.contains("is KAgent's own folder"), "{e}");
        }
        assert!(check_folder(&r.folder.path().to_string_lossy(), (config.clone(), data.clone())).await.is_ok(), "the parent of the two is not inside them");
    }

    #[tokio::test]
    async fn only_the_owners_own_conversations_by_an_id_that_names_one() {
        let mut r = rig().await;
        for origin in [SessionOrigin::Task, SessionOrigin::Alert, SessionOrigin::Telegram, SessionOrigin::Run] {
            let id = r.session("job", origin, None).await;
            for input in [json!({"action": "archive", "session": id}), json!({"action": "move", "session": id, "path": ""})] {
                refused(&r.run(input).await, "is not one of the owner's own conversations");
            }
            assert!(!r.meta(&id).await.archived);
        }
        let parent = r.session("parent", SessionOrigin::Chat, None).await;
        let child = r.session("child", SessionOrigin::Subagent, Some(&parent)).await;
        refused(&r.run(json!({"action": "archive", "session": child})).await, "is not one of the owner's own conversations");
        assert_eq!(r.changes(), 0, "nothing was changed, so nothing was announced");
        refused(&r.run(json!({"action": "archive", "session": "no-such"})).await, "no session no-such");
        refused(&r.run(json!({"action": "archive"})).await, "needs `session`");
        refused(&r.run(json!({"action": "archive", "session": "  "})).await, "never defaults to this one");
        // Two sessions that start the same way: the start is not enough.
        for id in ["abc1", "abc2"] {
            r.agent.store().save_meta(&SessionMeta::new(id.into(), "twin", SessionOrigin::Chat, None, chrono::Utc::now())).await.unwrap();
        }
        refused(&r.run(json!({"action": "archive", "session": "abc"})).await, "starts more than one session");
        assert!(!r.meta("abc1").await.archived && !r.meta("abc2").await.archived);
    }

    #[tokio::test]
    async fn a_conversation_with_a_turn_running_is_refused_and_so_is_its_parent() {
        let mut r = rig().await;
        let id = r.session("busy", SessionOrigin::Chat, None).await;
        let _turn = r.start(&id).await;
        refused(&r.run(json!({"action": "archive", "session": id})).await, "is running: stop it first");
        refused(&r.run(json!({"action": "move", "session": id, "path": ""})).await, "is running: stop it first");
        assert!(!r.meta(&id).await.archived);
        // A subagent that runs keeps the conversation that started it where it is.
        let parent = r.session("parent", SessionOrigin::Chat, None).await;
        let child = r.session("child", SessionOrigin::Subagent, Some(&parent)).await;
        let _child_turn = r.start(&child).await;
        refused(&r.run(json!({"action": "archive", "session": parent})).await, "is running: stop it first");
        assert!(!r.meta(&parent).await.archived);
        assert_eq!(r.changes(), 0);
        r.agent.cancel(&id).await;
        r.agent.cancel(&child).await;
    }

    #[tokio::test]
    async fn the_class_is_that_of_export_there_is_no_delete_and_without_an_agent_nothing_changes() {
        let r = rig().await;
        let a = |action: &str| r.tool.assess(&json!({"action": action}));
        for action in ["list", "read"] {
            assert!(a(action).read_only && !a(action).needs_approval, "{action}");
        }
        let export = a("export");
        for action in ["archive", "move"] {
            let c = a(action);
            assert_eq!((c.read_only, c.needs_approval, c.always_ask, c.destructive, c.risk), (export.read_only, export.needs_approval, export.always_ask, export.destructive, export.risk), "{action} is assessed as export is");
            assert!(!c.read_only && !c.needs_approval && !c.destructive);
        }
        let actions = r.tool.contract().input_schema["properties"]["action"]["enum"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>();
        assert_eq!(actions, ["list", "read", "export", "archive", "move"], "no delete, no unarchive");
        let id = r.agent.store().create("t").await.unwrap().id;
        refused(&r.run(json!({"action": "delete", "session": id})).await, "action must be list, read, export, archive or move");
        assert!(r.agent.store().meta(&id).await.is_ok(), "nothing was deleted");
        // The tool the tests of the registry build has no agent behind it.
        let bare = Sessions::new(r._dir.path().join("sessions")).unwrap();
        let out = bare.call(json!({"action": "archive", "session": id}), ToolContext::standalone(Duration::from_secs(5), 100_000)).await.unwrap();
        refused(&out, "the agent is not attached");
        assert!(!r.agent.store().meta(&id).await.unwrap().archived);
    }
}
