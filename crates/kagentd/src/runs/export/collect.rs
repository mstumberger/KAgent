//! What goes into an export (workflows.md section 33.2), as it is read: nothing here is clean yet. Only regular files of the run's folder
//! are read; a link is not followed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use kagent_core::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};
use kagent_core::protocol::Role as MessageRole;
use kagent_core::secrets::REMOVED;
use kagent_core::session::SessionStore;
use kagent_core::workflow::prompt_log::{self, SentPrompt};
use kagent_core::workflow::{Role, Run, Task};
use serde_json::{json, Value};

use super::left_out;

/// The most bytes read of one file of the run folder.
const MAX_READ: u64 = 4 * 1024 * 1024;
/// The most bytes of the run folder one export reads; a file past that is a `notRecorded` row.
pub const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const FULL: &str = "the export reached 64 MiB";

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
    pub what: String,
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

const LINK: &str = "a link or unreadable: not followed";

/// Whether a folder of the run is there as a folder itself: `Ok(false)` without one.
fn is_folder(dir: &Path) -> Result<bool, &'static str> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(_) => Err("not a folder: not followed"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("cannot be read"),
    }
}

/// The text of a regular file, `Ok(None)` when it is not there. A link is not followed: the kind is asked of the open file.
fn read(path: &Path, room: &mut u64) -> Result<Option<String>, &'static str> {
    let file = match std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(LINK),
    };
    let Some(size) = file.metadata().ok().filter(|m| m.is_file()).map(|m| m.len().min(MAX_READ)) else { return Err("not a regular file") };
    let Some(left) = room.checked_sub(size) else { return Err(FULL) };
    *room = left;
    let mut bytes = Vec::new();
    file.take(MAX_READ + 1).read_to_end(&mut bytes).map_err(|_| "cannot be read")?;
    let cut = bytes.len() as u64 > MAX_READ;
    bytes.truncate(MAX_READ as usize);
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if cut {
        text.push_str("\n[cut: the file is over 4 MiB]");
    }
    Ok(Some(text))
}

/// The names of the files in a folder of the run, in order.
fn names(dir: &Path) -> Result<Vec<String>, &'static str> {
    if !is_folder(dir)? {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = std::fs::read_dir(dir).map_err(|_| "cannot be read")?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    Ok(out)
}

/// The row of a file or folder of the run that is not exported.
fn skipped(rows: &mut Vec<Note>, role: &'static str, name: &str, why: &str) {
    rows.push(Note { session: String::new(), role, what: format!("{name}: {why}") });
}

/// What is the engine's or a device's and not the run's record: each task's `baseline` and the name of the paired device.
fn without_private(record: &mut Value) {
    if let Some(url) = record.pointer_mut("/pushAddress/url") {
        if let Some(account_less) = url.as_str().map(super::identity::without_account) {
            *url = Value::String(account_less);
        }
    }
    // The account of the repository, in what a push showed and in the address of its pull request.
    for push in record.get_mut("pushes").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(path) = push.pointer_mut("/facts/path") {
            let account_less = path.as_str().map(|p| {
                let (root, rest) = p.strip_prefix('/').map_or(("", p), |rest| ("/", rest));
                rest.split_once('/').map_or_else(|| p.to_string(), |(_, repo)| format!("{root}{REMOVED}/{repo}"))
            });
            if let Some(account_less) = account_less {
                *path = Value::String(account_less);
            }
        }
        if let Some(url) = push.pointer_mut("/pullRequest/url") {
            if let Some(account_less) = url.as_str().map(super::identity::without_account) {
                *url = Value::String(account_less);
            }
        }
    }
    if let Some(tasks) = record.get_mut("tasks").and_then(Value::as_array_mut) {
        tasks.iter_mut().filter_map(Value::as_object_mut).for_each(|t| {
            t.remove("baseline");
        });
    }
    if let Some(by) = record.get_mut("startedBy").and_then(Value::as_object_mut) {
        by.remove("name");
    }
    if let Some(words) = record.get_mut("words").and_then(Value::as_array_mut) {
        words.iter_mut().filter_map(Value::as_object_mut).for_each(|by| {
            by.remove("name");
        });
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

pub async fn collect(run: &Run, dir: &Path, sessions: &SessionStore, mut room: u64) -> Collected {
    let mut items = Vec::new();
    let mut record = crate::runs::http::run_json(run);
    without_protect_base(&mut record);
    without_private(&mut record);
    let pins = record.as_object_mut().and_then(|o| o.remove("pins")).filter(|p| !p.is_null());
    items.push(item(&[], "run", ".json", "run_record", Body::Json(record)));
    if let Some(pins) = pins {
        items.push(item(&[], "pins", ".json", "pins", Body::Json(pins)));
    }
    let mut out = Collected { items, not_recorded: Vec::new(), left_out: Vec::new(), withheld: 0 };
    plan(dir, run, &mut out.items, &mut out.not_recorded, &mut room);
    messages(run, dir, &mut out.items, &mut out.not_recorded, &mut room);
    for task in &run.tasks {
        attempts(task, &mut out.items);
    }
    for worker in workers(run, dir, sessions, &mut out.not_recorded).await {
        prompts(run, dir, sessions, &worker, &mut out, &mut room).await;
    }
    out.withheld = run.pins.as_ref().map_or(0, |p| p.profiles.iter().filter(|p| p.withheld.is_some()).count());
    out
}

fn plan(dir: &Path, run: &Run, items: &mut Vec<Item>, rows: &mut Vec<Note>, room: &mut u64) {
    let writer = run.planner_session.as_ref().map_or_else(|| "engine".to_string(), |s| format!("{}:{s}", Role::Planner.word()));
    let mut add = |extension: &'static str, body: Body| {
        items.push(Item { step: Some(Role::Planner.word()), writer: writer.clone(), ..item(&[], "plan", extension, "plan", body) });
    };
    match read(&dir.join("plan.json"), room) {
        Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
            Ok(mut v) => {
                without_protect_base(&mut v);
                without_private(&mut v);
                add(".json", Body::Json(v));
            }
            // A damaged file could hold what is stripped above: it is left out.
            Err(_) => skipped(rows, "plan", "plan.json", "damaged"),
        },
        Ok(None) => {}
        Err(why) => skipped(rows, "plan", "plan.json", why),
    }
    match read(&dir.join("plan.md"), room) {
        Ok(Some(text)) => add(".md", Body::Text(text)),
        Ok(None) => {}
        Err(why) => skipped(rows, "plan", "plan.md", why),
    }
}

fn messages(run: &Run, dir: &Path, items: &mut Vec<Item>, rows: &mut Vec<Note>, room: &mut u64) {
    let folder = dir.join("messages");
    let found = names(&folder).unwrap_or_else(|why| {
        skipped(rows, "message", "messages", why);
        Vec::new()
    });
    for name in &found {
        let text = match read(&folder.join(name), room) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(why) => {
                skipped(rows, "message", &format!("messages/{name}"), why);
                continue;
            }
        };
        let stem = name.strip_suffix(".txt").unwrap_or(name);
        let task = run.messages.iter().find(|m| m.id == stem).map(|m| m.task.clone());
        items.push(Item { task, ..item(&["messages"], stem, ".txt", "message", Body::Text(text)) });
    }
    // A long message whose file the record names and the folder does not hold.
    for file in run.messages.iter().filter_map(|m| m.file.as_deref()) {
        if !found.iter().any(|name| file == format!("messages/{name}")) {
            skipped(rows, "message", file, "the file is gone");
        }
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

/// Every worker the run knows: the planner, the workers of the tasks, and any other with a stored request (an earlier planner). A
/// stored request counts only under its session's own name, and one the record does not name only when the run's session started it.
async fn workers(run: &Run, dir: &Path, sessions: &SessionStore, rows: &mut Vec<Note>) -> Vec<Worker> {
    let mut out: BTreeMap<String, Worker> = BTreeMap::new();
    if let Some(session) = &run.planner_session {
        out.insert(session.clone(), Worker { session: session.clone(), role: Role::Planner, task: String::new(), attempt: None, round: None });
    }
    for task in &run.tasks {
        for w in &task.workers {
            if let Some(role) = role_of(&w.role) {
                out.entry(w.session.clone()).or_insert_with(|| Worker { session: w.session.clone(), role, task: task.id.clone(), attempt: Some(w.attempt), round: Some(w.round) });
            }
        }
    }
    let folder = dir.join("prompts");
    let found = names(&folder).unwrap_or_else(|why| {
        skipped(rows, "prompt", "prompts", why);
        Vec::new()
    });
    for name in found {
        // The marker of a request over the limit is told by its worker's row.
        if name.strip_suffix(".over").is_some_and(|s| out.contains_key(s)) {
            continue;
        }
        let shown = format!("prompts/{name}");
        // Only to learn whose it is: the bytes are counted when the request is exported.
        let sent = match read(&folder.join(&name), &mut { MAX_READ }) {
            Ok(Some(text)) => serde_json::from_str::<SentPrompt>(&text).ok(),
            Ok(None) => continue,
            Err(why) => {
                skipped(rows, "prompt", &shown, why);
                continue;
            }
        };
        let Some((sent, role)) = sent.and_then(|s| role_of(&s.role).map(|role| (s, role))) else {
            skipped(rows, "prompt", &shown, "not a stored request");
            continue;
        };
        if name != format!("{}.json", sent.session) {
            skipped(rows, "prompt", &shown, "the file names another session");
        } else if !out.contains_key(&sent.session) {
            match sessions.meta(&sent.session).await {
                Ok(meta) if meta.parent.as_deref() == Some(run.run_session.as_str()) => {
                    out.insert(sent.session.clone(), Worker { session: sent.session, role, task: sent.task, attempt: None, round: None });
                }
                _ => skipped(rows, "prompt", &shown, "its session is not one of this run"),
            }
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

async fn prompts(run: &Run, dir: &Path, sessions: &SessionStore, worker: &Worker, out: &mut Collected, room: &mut u64) {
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
            out.items.push(file("stored", ".md", "prompt_stored", Body::Text(text)));
        }
        None => out.not_recorded.push(Note { session: worker.session.clone(), role, what: "stored".into() }),
    }
    let folder = dir.join("prompts");
    let path = prompt_log::path_of(dir, &worker.session).filter(|_| matches!(is_folder(&folder), Ok(true)));
    let sent = match path.as_deref().map(|p| read(p, room)) {
        Some(Ok(Some(text))) => serde_json::from_str::<SentPrompt>(&text).ok().filter(|s| s.session == worker.session).ok_or("sent: the stored file is not this worker's request".to_string()),
        Some(Err(why)) => Err(format!("sent: {why}")),
        _ if path.is_some_and(|p| p.with_extension("over").exists()) => Err("sent: the run's stored requests reached 16 MiB".into()),
        _ => Err("sent".into()),
    };
    match sent {
        Ok(mut sent) => {
            // Cut and withheld at the write already; done again, so a file from elsewhere cannot bring it in.
            left_out::prompt(&mut sent);
            left.extend(sent.left_out.iter().filter_map(|n| left_out::word(n)));
            if let Some(why) = prompt_log::withheld(run, &worker.task, worker.role) {
                sent.system = format!("[not stored: {why}]");
            }
            out.items.push(file("sent", ".json", "prompt_sent", Body::Json(json!(sent))));
        }
        Err(what) => out.not_recorded.push(Note { session: worker.session.clone(), role, what }),
    }
    out.left_out.extend(left.into_iter().map(|what| Note { session: worker.session.clone(), role, what: what.into() }));
}
