//! The state of the five groups in this daemon run: what each last listed, whether one is listing or removing, and the cancel flag.
//! In memory (a restart forgets it). A group is listed only through `start_list` or `list_now`, which the owner's press or the agent's
//! read-only action calls; nothing here has a timer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::model::*;
use super::{Cx, Params};
use crate::tool::ToolContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Running,
    Removing,
    Done,
    Failed,
}

struct Slot {
    phase: Phase,
    cancel: Arc<AtomicBool>,
    list: Option<GroupList>,
    error: Option<String>,
    params: Params,
}

static SLOTS: Mutex<Option<HashMap<Group, Slot>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<Group, Slot>) -> R) -> R {
    let mut g = SLOTS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub phase: Phase,
    pub error: Option<String>,
    pub list: Option<GroupList>,
}

pub fn status(group: Group) -> Status {
    with(|m| {
        let s = m.get(&group);
        Status { id: group.id(), name: group.name(), blurb: group.blurb(), phase: s.map_or(Phase::Idle, |s| s.phase), error: s.and_then(|s| s.error.clone()), list: s.and_then(|s| s.list.clone()) }
    })
}

pub fn all() -> Vec<Status> {
    GROUPS.iter().map(|g| status(*g)).collect()
}

pub fn last(group: Group) -> Option<GroupList> {
    with(|m| m.get(&group).and_then(|s| s.list.clone()))
}

pub fn params(group: Group) -> Params {
    with(|m| m.get(&group).map(|s| s.params).unwrap_or_default())
}

/// Mark the group busy; an error when it already is.
pub fn begin(group: Group, phase: Phase) -> Result<Arc<AtomicBool>, String> {
    with(|m| {
        let s = m.entry(group).or_insert_with(|| Slot { phase: Phase::Idle, cancel: Arc::new(AtomicBool::new(false)), list: None, error: None, params: Params::default() });
        if matches!(s.phase, Phase::Running | Phase::Removing) {
            return Err(format!("{} is {} already", group.name(), if s.phase == Phase::Running { "being listed" } else { "being cleaned" }));
        }
        s.phase = phase;
        s.error = None;
        s.cancel = Arc::new(AtomicBool::new(false));
        Ok(s.cancel.clone())
    })
}

fn finish(group: Group, list: Option<GroupList>, error: Option<String>) {
    with(|m| {
        if let Some(s) = m.get_mut(&group) {
            s.phase = if error.is_some() { Phase::Failed } else { Phase::Done };
            if list.is_some() {
                s.list = list;
            }
            s.error = error;
        }
    });
}

pub fn end_removal(group: Group, list: Option<GroupList>) {
    finish(group, list, None);
}

pub fn cancel(group: Group) {
    with(|m| {
        if let Some(s) = m.get(&group).filter(|s| s.phase == Phase::Running) {
            s.cancel.store(true, Ordering::Relaxed);
        }
    });
}

/// List `group` now and keep the result. The agent's read-only action and the page's listing both end here.
pub async fn list_now(group: Group, ctx: &ToolContext, params: Params) -> Result<GroupList, String> {
    params.check(group)?;
    let cancel = begin(group, Phase::Running)?;
    with(|m| {
        if let Some(s) = m.get_mut(&group) {
            s.params = params;
        }
    });
    let cx = Cx::real(ctx, group, params, cancel);
    let list = super::list_group(group, &cx).await;
    finish(group, Some(list.clone()), None);
    Ok(list)
}

/// The owner's press: listing runs in the background and the page polls `status`.
pub fn start_list(group: Group, ctx: ToolContext, params: Params) -> Result<(), String> {
    params.check(group)?;
    let cancel = begin(group, Phase::Running)?;
    with(|m| {
        if let Some(s) = m.get_mut(&group) {
            s.params = params;
        }
    });
    tokio::spawn(async move {
        let cx = Cx::real(&ctx, group, params, cancel);
        let list = super::list_group(group, &cx).await;
        finish(group, Some(list), None);
    });
    Ok(())
}
