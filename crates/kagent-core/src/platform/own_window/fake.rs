//! A fake desktop for the tests of the input tools: windows by id, the active one, the one under the pointer, and every command run.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{Desk, Session};
use crate::platform::active::Focused;
use crate::tool::ToolContext;
use crate::tools::exec::ExecResult;

pub struct FakeDesk {
    pub session: Session,
    /// The windows by id.
    pub windows: HashMap<String, Focused>,
    /// The active window's id; `None` with `active_known` false: this session cannot say.
    pub active: Option<String>,
    pub active_known: bool,
    /// The window under the pointer after a move.
    pub pointer: Option<String>,
    pub confirm: bool,
    /// A standing confirmation (`own_window::standing`) this desk counts as open while it is there: the real desk counts every one.
    pub standing: Option<String>,
    /// What `xdotool search` finds: the words after `search`, joined by a space, and the ids.
    pub found: HashMap<String, Vec<String>>,
    pub ran: Mutex<Vec<Vec<String>>>,
    /// The window a key press makes active (an `alt+Tab`): after the first command that presses a key, this one is active.
    pub key_switches_to: Option<String>,
    switched: Mutex<bool>,
}

pub const OWN: &str = "101";
pub const OTHER: &str = "202";

impl FakeDesk {
    /// An X11 desktop with KAgent's window (101) and a Konsole (202); the Konsole is active and under the pointer.
    pub fn x11() -> Self {
        let mut windows = HashMap::new();
        windows.insert(OWN.to_string(), Focused { class: "kagent-app".into(), title: "KAgent".into(), pid: 11 });
        windows.insert(OTHER.to_string(), Focused { class: "konsole".into(), title: "bash".into(), pid: 22 });
        Self { session: Session::X11, windows, active: Some(OTHER.into()), active_known: true, pointer: Some(OTHER.into()), confirm: false, standing: None, found: HashMap::new(), ran: Mutex::new(Vec::new()), key_switches_to: None, switched: Mutex::new(false) }
    }

    pub fn find(mut self, by: &[&str], ids: &[&str]) -> Self {
        self.found.insert(by.join(" "), ids.iter().map(|s| s.to_string()).collect());
        self
    }

    pub fn ran(&self) -> Vec<Vec<String>> {
        self.ran.lock().unwrap().clone()
    }

    /// Commands that click, type or press a key (not a move, an activation or a pause).
    pub fn inputs(&self) -> Vec<Vec<String>> {
        self.ran().into_iter().filter(|c| c.iter().any(|w| ["click", "type", "key"].contains(&w.as_str()))).collect()
    }
}

#[async_trait]
impl Desk for FakeDesk {
    fn session(&self) -> Session {
        self.session
    }
    fn has(&self, _program: &str) -> bool {
        true
    }
    fn confirm_open(&self) -> bool {
        self.confirm
    }
    fn standing_cards(&self) -> Vec<String> {
        self.standing.iter().filter(|id| super::standing().contains(id)).cloned().collect()
    }
    async fn active(&self, _ctx: &ToolContext) -> Result<Option<Focused>, String> {
        if !self.active_known {
            return Err("this session does not tell which window has the focus".into());
        }
        let active = if *self.switched.lock().unwrap() { self.key_switches_to.as_ref() } else { self.active.as_ref() };
        Ok(active.and_then(|id| self.windows.get(id).cloned()))
    }
    async fn window(&self, _ctx: &ToolContext, id: &str) -> Result<Option<Focused>, String> {
        Ok(self.windows.get(id).cloned())
    }
    async fn search(&self, _ctx: &ToolContext, by: &[String], last: bool) -> Result<Option<String>, String> {
        let ids = self.found.get(&by.join(" ")).cloned().unwrap_or_default();
        Ok(if last { ids.last().cloned() } else { ids.first().cloned() })
    }
    async fn pointer(&self, _ctx: &ToolContext) -> Result<Option<String>, String> {
        Ok(self.pointer.clone())
    }
    async fn run(&self, _ctx: &ToolContext, argv: &[String]) -> anyhow::Result<ExecResult> {
        self.ran.lock().unwrap().push(argv.to_vec());
        if self.key_switches_to.is_some() && argv.iter().any(|w| w == "key") {
            *self.switched.lock().unwrap() = true;
        }
        Ok(ExecResult { code: Some(0), stdout: String::new(), stderr: String::new(), ..Default::default() })
    }
}
