//! The data of the cleanup groups (docs/specs/health.md section 7.1): an item, its plan, a listing.

use std::path::PathBuf;

use serde::Serialize;

/// The six groups of the Disk page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Dev,
    Docker,
    Models,
    Vms,
    Old,
    Browsers,
}

pub const GROUPS: [Group; 6] = [Group::Dev, Group::Docker, Group::Models, Group::Vms, Group::Old, Group::Browsers];

/// The most items a listing keeps (the largest ones).
pub const MAX_ITEMS: usize = 200;

impl Group {
    pub fn id(self) -> &'static str {
        match self {
            Group::Dev => "dev",
            Group::Docker => "docker",
            Group::Models => "models",
            Group::Vms => "vms",
            Group::Old => "old",
            Group::Browsers => "browsers",
        }
    }
    pub fn parse(id: &str) -> Option<Group> {
        GROUPS.into_iter().find(|g| g.id() == id)
    }
    pub fn name(self) -> &'static str {
        match self {
            Group::Dev => "Developer caches",
            Group::Docker => "Docker and Podman",
            Group::Models => "Models",
            Group::Vms => "Virtual machines",
            Group::Old => "Old large files",
            Group::Browsers => "Browser caches",
        }
    }
    pub fn blurb(self) -> &'static str {
        match self {
            Group::Dev => "Caches of cargo, npm, pnpm, yarn, pip, Go, Gradle and Maven, and build folders of projects not touched for a while.",
            Group::Docker => "Dangling images, stopped containers, unused volumes and the build cache.",
            Group::Models => "Ollama, Hugging Face, KAgent's own models and OCR engines, other model folders.",
            Group::Vms => "Disk images of virtual machines. Listed only: remove a machine in the program that made it.",
            Group::Browsers => "Cache folders of Brave, Chrome, Chromium and Firefox. Never profiles, cookies, history, logins or extensions; not offered while the browser runs.",
            Group::Old => "Large files in the home folder that were not read or changed for a long time. Removed to the trash only.",
        }
    }
    /// The seconds a listing may take.
    pub fn deadline_secs(self) -> u64 {
        match self {
            Group::Dev | Group::Docker | Group::Old | Group::Browsers => 25,
            Group::Models => 20,
            Group::Vms => 15,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Safe,
    Warn,
    InUse,
    ListOnly,
}

/// How an item is removed. Chosen at listing time, recomputed and checked again at removal.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Not removable (in use, list only).
    None,
    /// A program with an argument list; never a shell.
    Cmd(Vec<String>),
    /// Moved to the trash; `parent` is the folder the item must sit directly in.
    Trash { path: PathBuf, parent: PathBuf },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub path: Option<String>,
    pub bytes: u64,
    /// Unix seconds.
    pub last_used: Option<i64>,
    pub state: State,
    pub warning: Option<String>,
    /// The sentence the confirm shows: the exact command, or "moved to the trash".
    pub how: String,
    pub removable: bool,
    #[serde(skip)]
    pub plan: Plan,
    /// Old files: the size and modification time at the listing (a file that changed since is not removed).
    #[serde(skip)]
    pub stamp: Option<(u64, i64)>,
}

impl Item {
    pub fn new(id: impl Into<String>, kind: &str, title: impl Into<String>, bytes: u64) -> Item {
        Item { id: id.into(), kind: kind.into(), title: title.into(), detail: String::new(), path: None, bytes, last_used: None, state: State::Warn, warning: None, how: String::new(), removable: false, plan: Plan::None, stamp: None }
    }
    pub fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = d.into();
        self
    }
    pub fn path(mut self, p: &std::path::Path) -> Self {
        self.path = Some(p.display().to_string());
        self
    }
    pub fn used(mut self, t: Option<i64>) -> Self {
        self.last_used = t;
        self
    }
    pub fn warn(mut self, w: impl Into<String>) -> Self {
        self.warning = Some(w.into());
        self
    }
    /// Removable by `plan` in state `state` (`safe` or `warn`).
    pub fn plan(mut self, state: State, plan: Plan) -> Self {
        self.how = match &plan {
            Plan::Cmd(argv) => argv.join(" "),
            Plan::Trash { .. } => "moved to the trash".into(),
            Plan::None => String::new(),
        };
        self.removable = matches!(state, State::Safe | State::Warn) && plan != Plan::None;
        self.state = state;
        self.plan = plan;
        self
    }
    /// Cannot be ticked, with the reason as the warning.
    pub fn blocked(mut self, state: State, reason: impl Into<String>) -> Self {
        self.state = state;
        self.removable = false;
        self.plan = Plan::None;
        self.warning = Some(reason.into());
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnerCommand {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GroupList {
    pub group: Option<Group>,
    /// Unix seconds.
    pub listed_at: i64,
    pub took_ms: u64,
    pub items: Vec<Item>,
    pub total_bytes: u64,
    pub removable_bytes: u64,
    /// Items in `items`, and how many were found before the cap.
    pub shown: usize,
    pub found: usize,
    pub partial: bool,
    pub partial_reason: Option<String>,
    /// `not available: ...`: no items, and why.
    pub unavailable: Option<String>,
    pub owner_commands: Vec<OwnerCommand>,
    pub note: Option<String>,
}

impl GroupList {
    pub fn unavailable(group: Group, why: impl Into<String>) -> GroupList {
        GroupList { group: Some(group), unavailable: Some(why.into()), ..Default::default() }
    }

    /// Keep the largest `MAX_ITEMS`, sorted by size, and add up.
    pub fn finish(group: Group, mut items: Vec<Item>, now: i64) -> GroupList {
        items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.id.cmp(&b.id)));
        let found = items.len();
        items.truncate(MAX_ITEMS);
        let note = (found > items.len()).then(|| format!("more than {MAX_ITEMS} found: showing the largest {MAX_ITEMS} of {found}"));
        let mut l = GroupList { group: Some(group), listed_at: now, shown: items.len(), found, note, ..Default::default() };
        l.total_bytes = items.iter().map(|i| i.bytes).sum();
        l.removable_bytes = items.iter().filter(|i| i.removable).map(|i| i.bytes).sum();
        l.items = items;
        l
    }

    pub fn cut(mut self, reason: &str) -> Self {
        self.partial = true;
        self.partial_reason = Some(reason.into());
        self
    }
}
