//! The daemon's real registry on a temporary folder, for the tests that need every tool (agent-loop.md D.4): the numbers of the
//! declarations, the search on the real tools, the gated run with the local model. The assembly follows `main.rs`; a tool
//! the daemon registers and this does not is found by `every_tool_of_the_spec_is_here`.

use std::sync::{Arc, OnceLock, RwLock};

use async_trait::async_trait;
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolSource};
use serde_json::{json, Value};

use crate::{browser, calendar, diagrams, local_models, memory, net, screen, screen_watch, settings, settings_tool, skills, tasks, tickets, ui, usage, watch, web, widgets};

/// Every tool of the daemon, built on `dir`. The handles that need a running daemon stay empty (their tools exist all the same).
pub fn full_registry(dir: &std::path::Path) -> ToolRegistry {
    full_registry_with(dir, &Default::default())
}

/// `full_registry` with the handle of `tool_search` the caller attaches to its agent.
pub fn full_registry_with(dir: &std::path::Path, search: &kagent_core::tools::discover::SearchAccess) -> ToolRegistry {
    let (events, _) = tokio::sync::broadcast::channel(16);
    let (config, data) = (dir.join("config"), dir.join("data"));
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let settings = settings::Settings::defaults();
    let catalog = kagent_providers::ProviderStore::builtin_catalog().unwrap();
    let providers = Arc::new(kagent_providers::ProviderStore::load(dir.join("providers.json"), catalog, &[]).unwrap());
    let skills = skills::SkillHub::new(&[], &[], events.clone(), dir.join("skill-usage.json"));
    let alerts = watch::AlertManager::new(data.join("alerts.json"), events.clone(), None, false);
    let mut registry = kagent_core::tools::builtin_registry();
    registry.register(Arc::new(watch::ListAlerts::new(alerts.clone())));
    registry.register(Arc::new(watch::ack::AckAlerts::new(alerts.clone())));
    for t in net::tools::all(net::Net::new(Default::default(), &config, &data, alerts)) {
        registry.register(t);
    }
    registry.register(Arc::new(skills.tool()));
    for tool in skills.author_tools() {
        registry.register(tool);
    }
    registry.register(Arc::new(tasks::TasksTool::new(tasks::TaskStore::load(&data, events.clone(), settings.tasks_config()))));
    registry.register(Arc::new(settings_tool::SettingsTool::new(Default::default())));
    registry.register(Arc::new(crate::seccheck::tool::SecurityCheckTool::new(Default::default(), Arc::new(|_: &kagent_core::tool::ToolContext| false))));
    registry.register(Arc::new(ui::UiTool::new(ui::UiHub::new(events.clone()))));
    registry.register(Arc::new(kagent_core::tools::sessions::Sessions::new(dir.join("sessions")).unwrap()));
    let todo = kagent_core::todo::TodoAccess::default();
    registry.register(Arc::new(kagent_core::todo::TodoWrite::new(todo.clone())));
    registry.register(Arc::new(kagent_core::goal::GoalEnd::new(todo.clone())));
    registry.register(Arc::new(kagent_core::todo::TodoRead::new(todo)));
    let plan = kagent_core::plan::PlanAccess::default();
    registry.register(Arc::new(kagent_core::plan::PlanEnter::new(plan.clone())));
    registry.register(Arc::new(kagent_core::plan::PlanExit::new(plan, data.join("plans"))));
    registry.register(Arc::new(kagent_core::ask::AskOwner::new(kagent_core::ask::AskAccess::default())));
    kagent_core::tools::agents::AgentAccess::default().register(&mut registry);
    kagent_core::tools::workflow::WorkflowAccess::default().register(&mut registry);
    search.register(&mut registry);
    let background = kagent_core::tools::background::Background::shared();
    registry.register(Arc::new(kagent_core::tools::tasktools::TaskOutput::new(background.clone())));
    registry.register(Arc::new(kagent_core::tools::tasktools::TaskStop::new(background)));
    registry.register(Arc::new(browser::Browser::from_settings(&data, &settings)));
    let cell: web::SettingsCell = Arc::new(OnceLock::new());
    let _ = cell.set(Arc::new(RwLock::new(settings.clone())));
    registry.register(Arc::new(screen::Screen::new(providers.clone(), cell.clone(), &data, Default::default())));
    let web = Arc::new(web::Web::new(cell.clone(), &config, &data, events.clone()));
    registry.register(web.fetch_tool());
    registry.register(web.search_tool());
    registry.register(Arc::new(crate::research::tool::ResearchTool::new(Default::default())));
    for tool in calendar::tools::all(&Default::default()) {
        registry.register(tool);
    }
    registry.register(Arc::new(local_models::tool::LocalModelsTool::new(Default::default())));
    registry.register(Arc::new(usage::tool::UsageTool::new(Default::default())));
    registry.register(Arc::new(tickets::tool::TicketsTool::new(Default::default())));
    registry.register(Arc::new(screen_watch::tool::ScreenWatchTool::new(Default::default())));
    registry.register(Arc::new(widgets::WidgetShow::new(Arc::new(widgets::Widgets::new(data.clone())))));
    registry.register(Arc::new(diagrams::DiagramShow::new(Arc::new(diagrams::Diagrams::new(data.clone())))));
    registry.register(Arc::new(crate::media::image::CreateImage::new(Default::default())));
    registry.register(Arc::new(crate::media::audio::CreateAudio::new(Default::default())));
    registry.register(Arc::new(crate::media::audio::Transcribe::new(Default::default())));
    registry.register(Arc::new(crate::media::recipe_run::RecipeRun::new(Default::default())));
    registry.register(Arc::new(crate::media::video::CreateVideo::new(Default::default())));
    registry.register(Arc::new(crate::media::music::CreateMusic::new(Default::default())));
    registry.register(Arc::new(crate::ocr::tool::ReadText::new(Default::default())));
    let hub = Arc::new(memory::MemoryHub::new(memory::MemoryStore::new(config.join("memory")), dir.join("sessions"), cell, events));
    hub.register(&mut registry);
    registry
}

/// A tool with the contract of a real one that does nothing and answers a fixed text: the schemas, the groups and the
/// permissions stay the real ones, nothing touches the machine.
pub struct Stub {
    contract: ToolContract,
    answer: String,
}

impl Stub {
    pub fn new(contract: ToolContract, answer: &str) -> Self {
        Self { contract, answer: answer.into() }
    }
}

#[async_trait]
impl Tool for Stub {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok(self.answer.clone()))
    }
}

/// A tool source that stands for the MCP servers of an owner: a filesystem server and a tracker, 12 tools in all.
pub struct FakeMcp(pub Vec<Arc<dyn Tool>>);

impl FakeMcp {
    pub fn typical() -> Self {
        let entries: [(&str, &str); 12] = [
            ("mcp__files__read_file", "Read the complete contents of a file as text. Handles various text encodings and returns an error when the path is outside the allowed folders."),
            ("mcp__files__write_file", "Create a new file or overwrite an existing file with new content. Use with caution as it will overwrite without warning."),
            ("mcp__files__list_directory", "Get a detailed listing of all files and directories in a specified path. Results distinguish files and directories with [FILE] and [DIR] prefixes."),
            ("mcp__files__search_files", "Recursively search for files and directories matching a pattern. Returns full paths to all matching items."),
            ("mcp__files__move_file", "Move or rename files and directories. Both source and destination must be inside the allowed folders."),
            ("mcp__files__get_file_info", "Retrieve detailed metadata about a file or directory: size, creation time, modified time, permissions and type."),
            ("mcp__tracker__list_issues", "List issues of a project with optional filters on state, assignee and label. Returns the key, the title and the state of each issue."),
            ("mcp__tracker__get_issue", "Get one issue by its key with its description, comments, links and history."),
            ("mcp__tracker__create_issue", "Create an issue in a project with a title, a description, a type and an optional assignee."),
            ("mcp__tracker__comment_issue", "Add a comment to an issue. The comment is shown under the account of the owner."),
            ("mcp__tracker__transition_issue", "Move an issue to another state of its workflow, for example from In Progress to Done."),
            ("mcp__tracker__search_issues", "Search issues with a query in the tracker's own query language and return the matching keys and titles."),
        ];
        let schema = json!({"type": "object", "properties": {"path": {"type": "string", "description": "the path or the key"}, "query": {"type": "string"}, "text": {"type": "string"}}});
        Self(entries.iter().map(|(n, d)| Arc::new(Stub::new(ToolContract::read_only(n, d, schema.clone()), "(stub)")) as Arc<dyn Tool>).collect())
    }
}

#[async_trait]
impl ToolSource for FakeMcp {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.0.iter().find(|t| t.contract().name == name).cloned()
    }
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.0.clone()
    }
    fn enabled(&self, _name: &str) -> bool {
        true
    }
    async fn stop_all(&self) {}
}

#[cfg(test)]
mod gated;
#[cfg(test)]
pub(crate) mod tests;
