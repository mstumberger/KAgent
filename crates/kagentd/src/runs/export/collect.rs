//! What goes into an export (workflows.md section 33.2), as it is read: nothing here is clean yet. Only regular files of the run's folder
//! are read; a link is not followed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use kagent_core::protocol::Role as MessageRole;
use kagent_core::session::SessionStore;
use kagent_core::workflow::prompt_log::{self, SentPrompt};
use kagent_core::workflow::{Role, Run, Task};
use serde_json::{json, Value};

use super::left_out;

/// The most bytes read of one file of the run folder.
const MAX_READ: u64 = 4 * 1024 * 1024;

pub enum Body {
    Json(Value),
    Text(String),
}

pub struct Item {
    pub folders: Vec<String>,
    pub stem: String,
    pub extension: &'static str,
    pub role: &'static str,
    pub step: Option<&'static str>,
    pub task: Option<String>,
    pub attempt: Option<u32>,
    pub round: Option<u32>,
    pub writer: String,
    pub body: Body,
}

/// What the manifest says of one worker: a file that is missing, or a block left out.
pub struct Note {
    pub session: String,
    pub role: &'static str,
    pub what: &'static str,
}

pub struct Collected {
    pub items: Vec<Item>,
    pub not_recorded: Vec<Note>,
    pub left_out: Vec<Note>,
    pub withheld: usize,
}

/// One worker of the run, as the record or its stored request knows it.
struct Worker {
    session: String,
    role: Role,
    task: String,
    attempt: Option<u32>,
    round: Option<u32>,
}

fn item(folders: &[&str], stem: &str, extension: &'static str, role: &'static str, body: Body) -> Item {
    Item { folders: folders.iter().map(|f| f.to_string()).collect(), stem: stem.into(), extension, role, step: None, task: None, attempt: None, round: None, writer: "engine".into(), body }
}

fn role_of(word: &str) -> Option<Role> {
    [Role::Planner, Role::Implementer, Role::Reviewer].into_iter().find(|r| r.word() == word)
}

/// A folder of the run that is a folder itself, not a link to one.
fn is_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

/// The text of a regular file.
fn read(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_READ + 1).read_to_end(&mut bytes).ok()?;
    let cut = bytes.len() as u64 > MAX_READ;
    bytes.truncate(MAX_READ as usize);
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if cut {
        text.push_str("\n[cut: the file is over 4 MiB]");
    }
    Some(text)
}

/// The names of the files in a folder of the run, in order.
fn names(dir: &Path) -> Vec<String> {
    if !is_folder(dir) {
        return Vec::new();
    }
    let mut out: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

/// What is the engine's or a device's and not the run's record: each task's `baseline` and the name of the paired device.
fn without_private(record: &mut Value) {
    if let Some(tasks) = record.get_mut("tasks").and_then(Value::as_array_mut) {
        tasks.iter_mut().filter_map(Value::as_object_mut).for_each(|t| {
            t.remove("baseline");
        });
    }
    if let Some(by) = record.get_mut("startedBy").and_then(Value::as_object_mut) {
        by.remove("name");
    }
}

/// `protectBase` out of a JSON value, wherever it stands (the run's JSON builder strips it from a run; a plan has tasks too).
fn without_protect_base(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.remove("protectBase");
            o.values_mut().for_each(without_protect_base);
        }
        Value::Array(a) => a.iter_mut().for_each(without_protect_base),
        _ => {}
    }
}

pub async fn collect(run: &Run, dir: &Path, sessions: &SessionStore) -> Collected {
    let mut items = Vec::new();
    let mut record = crate::runs::http::run_json(run);
    without_protect_base(&mut record);
    without_private(&mut record);
    let pins = record.as_object_mut().and_then(|o| o.remove("pins")).filter(|p| !p.is_null());
    items.push(item(&[], "run", ".json", "run_record", Body::Json(record)));
    if let Some(pins) = pins {
        items.push(item(&[], "pins", ".json", "pins", Body::Json(pins)));
    }
    plan(run, dir, &mut items);
    messages(run, dir, &mut items);
    for task in &run.tasks {
        attempts(task, &mut items);
    }
    let (mut not_recorded, mut left_out) = (Vec::new(), Vec::new());
    for worker in workers(run, dir) {
        prompts(run, dir, sessions, &worker, &mut items, &mut not_recorded, &mut left_out).await;
    }
    let withheld = run.pins.as_ref().map_or(0, |p| p.profiles.iter().filter(|p| p.withheld.is_some()).count());
    Collected { items, not_recorded, left_out, withheld }
}

fn plan(run: &Run, dir: &Path, items: &mut Vec<Item>) {
    let writer = run.planner_session.as_ref().map_or_else(|| "engine".to_string(), |s| format!("{}:{s}", Role::Planner.word()));
    let mut add = |extension: &'static str, body: Body| {
        items.push(Item { step: Some(Role::Planner.word()), writer: writer.clone(), ..item(&[], "plan", extension, "plan", body) });
    };
    if let Some(text) = read(&dir.join("plan.json")) {
        match serde_json::from_str::<Value>(&text) {
            Ok(mut v) => {
                without_protect_base(&mut v);
                without_private(&mut v);
                add(".json", Body::Json(v));
            }
            // A damaged file could hold what is stripped above: it is left out.
            Err(e) => tracing::warn!("run {}: plan.json is not exported: {e}", run.id),
        }
    }
    if let Some(text) = read(&dir.join("plan.md")) {
        add(".md", Body::Text(text));
    }
}

fn messages(run: &Run, dir: &Path, items: &mut Vec<Item>) {
    let folder = dir.join("messages");
    for name in names(&folder) {
        let Some(text) = read(&folder.join(&name)) else { continue };
        let stem = name.strip_suffix(".txt").unwrap_or(&name);
        let task = run.messages.iter().find(|m| m.id == stem).map(|m| m.task.clone());
        items.push(Item { task, ..item(&["messages"], stem, ".txt", "message", Body::Text(text)) });
    }
}

/// One file per attempt: its workers and the rounds they worked in. A round that no worker of an attempt claims goes with the last one.
fn attempts(task: &Task, items: &mut Vec<Item>) {
    let numbers: BTreeSet<u32> = task.attempts.iter().map(|a| a.n).chain(task.workers.iter().map(|w| w.attempt)).collect();
    let numbers: Vec<u32> = if numbers.is_empty() && !task.rounds.is_empty() { vec![0] } else { numbers.into_iter().collect() };
    let claimed: BTreeSet<u32> = task.workers.iter().map(|w| w.round).collect();
    for n in &numbers {
        let workers: Vec<_> = task.workers.iter().filter(|w| w.attempt == *n).collect();
        let last = Some(n) == numbers.last();
        let rounds: Vec<_> = task.rounds.iter().filter(|r| workers.iter().any(|w| w.round == r.round) || (last && !claimed.contains(&r.round))).collect();
        let body = json!({"task": task.id, "n": n, "attempt": task.attempts.iter().find(|a| a.n == *n), "workers": workers, "rounds": rounds});
        items.push(Item { task: Some(task.id.clone()), attempt: Some(*n), ..item(&["attempts", &task.id], &n.to_string(), ".json", "attempt", Body::Json(body)) });
    }
}

/// Every worker the run knows: the planner, the workers of the tasks, and any other with a stored request (an earlier planner).
fn workers(run: &Run, dir: &Path) -> Vec<Worker> {
    let mut out: BTreeMap<String, Worker> = BTreeMap::new();
    let mut add = |w: Worker| {
        out.entry(w.session.clone()).or_insert(w);
    };
    if let Some(session) = &run.planner_session {
        add(Worker { session: session.clone(), role: Role::Planner, task: String::new(), attempt: None, round: None });
    }
    for task in &run.tasks {
        for w in &task.workers {
            if let Some(role) = role_of(&w.role) {
                add(Worker { session: w.session.clone(), role, task: task.id.clone(), attempt: Some(w.attempt), round: Some(w.round) });
            }
        }
    }
    let folder = dir.join("prompts");
    for name in names(&folder) {
        let Some(sent) = read(&folder.join(&name)).and_then(|t| serde_json::from_str::<SentPrompt>(&t).ok()) else { continue };
        if let Some(role) = role_of(&sent.role) {
            add(Worker { session: sent.session, role, task: sent.task, attempt: None, round: None });
        }
    }
    out.into_values().collect()
}

/// The profile's prompt as the run's pins recorded it.
fn profile_prompt(run: &Run, worker: &Worker) -> String {
    let Some(pins) = &run.pins else { return "Not recorded: this run has no pins.".into() };
    if let Some(why) = prompt_log::withheld(run, &worker.task, worker.role) {
        return format!("Not recorded: {why}");
    }
    let Some(name) = prompt_log::profile_of(run, &worker.task, worker.role) else { return "Not recorded here: the profile of a reviewer the team chose is in pins.json.".into() };
    match pins.profiles.iter().find(|p| p.name == name) {
        Some(p) => match &p.subagent {
            Some(profile) => format!("Profile `{name}`:\n\n{}", profile.prompt),
            None => format!("Profile `{name}` is a coding agent's: it has no prompt."),
        },
        None => format!("Not recorded: the pins hold no profile `{name}`."),
    }
}

async fn prompts(run: &Run, dir: &Path, sessions: &SessionStore, worker: &Worker, items: &mut Vec<Item>, not_recorded: &mut Vec<Note>, left_out: &mut Vec<Note>) {
    let role = worker.role.word();
    // The owner's memory and the session digest, cut before the scrub (33.4).
    let mut left = BTreeSet::new();
    let file = |stem: &str, extension: &'static str, kind: &'static str, body: Body| Item {
        step: Some(role),
        task: (!worker.task.is_empty()).then(|| worker.task.clone()),
        attempt: worker.attempt,
        round: worker.round,
        ..item(&["prompts", &worker.session], stem, extension, kind, body)
    };
    let brief = sessions.load_messages(&worker.session).await.ok().and_then(|m| m.into_iter().find(|m| m.role == MessageRole::User)).map(|m| m.content);
    match brief {
        Some(mut brief) => {
            left_out::message(&mut brief, &mut left);
            let text = format!("# The brief\n\n{brief}\n\n# The profile's prompt as the run recorded it\n\n{}\n", profile_prompt(run, worker));
            items.push(file("stored", ".md", "prompt_stored", Body::Text(text)));
        }
        None => not_recorded.push(Note { session: worker.session.clone(), role, what: "stored" }),
    }
    let folder = dir.join("prompts");
    let sent = prompt_log::path_of(dir, &worker.session)
        .filter(|_| is_folder(&folder))
        .and_then(|p| read(&p))
        .and_then(|t| serde_json::from_str::<SentPrompt>(&t).ok());
    match sent {
        Some(mut sent) => {
            // Cut and withheld at the write already; done again, so a file from elsewhere cannot bring it in.
            left_out::prompt(&mut sent);
            left.extend(sent.left_out.iter().filter_map(|n| left_out::word(n)));
            if let Some(why) = prompt_log::withheld(run, &worker.task, worker.role) {
                sent.system = format!("[not stored: {why}]");
            }
            items.push(file("sent", ".json", "prompt_sent", Body::Json(json!(sent))));
        }
        None => not_recorded.push(Note { session: worker.session.clone(), role, what: "sent" }),
    }
    left_out.extend(left.into_iter().map(|what| Note { session: worker.session.clone(), role, what }));
}
