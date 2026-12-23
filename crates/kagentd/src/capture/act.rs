//! What a capture becomes (extension.md section 6.3): a ticket, a ticket and a conversation, a conversation, or a memory candidate. A
//! failure after something was made undoes it, so a refused capture leaves nothing behind.

use axum::http::StatusCode;
use chrono::Utc;
use kagent_core::agent::{SendOutcome, TurnOpts};
use kagent_core::protocol::Via;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::compose;
use super::input::{Action, Checked};
use super::items::Item;
use super::keys::KeyView;
use super::Capture;
use crate::memory::{MemoryError, MemorySource, MemoryType, NewMemory, Origin, SaveMode};
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tickets::{By, Create, Link, LinkKind, State, TicketError};

/// The `from` of a capture's origin (memory.md section 11): the page's URL is its `path`.
pub const BROWSER: &str = "browser";

/// The memory file's size limit (memory.md section 1).
const MEMORY_CHARS: usize = 4000;

/// The `ticket` and `remember` actions in one place: the owner reads the result of a capture in KAgent's own window.
fn window(path: &str) -> String {
    format!("http://127.0.0.1:7878{path}")
}

fn ticket_error(e: TicketError) -> HttpError {
    HttpError::from(e)
}

fn link(value: &str, label: &str) -> Option<Link> {
    (value.chars().count() <= crate::tickets::MAX_LINK_VALUE).then(|| Link { kind: LinkKind::Url, value: value.to_string(), label: label.chars().take(100).collect() })
}

fn links_of(c: &Checked) -> Vec<Link> {
    [link(&c.url, &c.title), c.fragment_url.as_deref().and_then(|u| link(u, "Open at the text")), c.link_url.as_deref().and_then(|u| link(u, "Linked page")), c.image_url.as_deref().and_then(|u| link(u, "Image"))].into_iter().flatten().collect()
}

/// The answer of a capture, from what the item says: the same for a first answer and for a retry.
pub fn answer(item: &Item) -> Value {
    json!({
        "id": item.id,
        "action": item.action,
        "ticket": item.ticket.as_ref().map(|k| json!({"key": k, "url": window(&format!("/tickets/{k}"))})),
        "conversation": item.conversation.as_ref().map(|id| json!({"id": id, "url": window(&format!("/chat/{id}"))})),
        "memory": item.memory.as_ref().map(|n| json!({"name": n, "url": window("/settings/memory")})),
    })
}

/// The state `GET /api/capture/:id` shows: what became of the pieces since.
pub fn state(cap: &Capture, item: &Item) -> Value {
    let mut out = answer(item);
    out["createdAt"] = json!(item.created_at);
    if let (Some(key), Some(ticket)) = (&item.ticket, out.get_mut("ticket")) {
        match cap.tickets.get(key) {
            Ok(t) => {
                ticket["title"] = json!(t.title);
                ticket["state"] = json!(t.state.word());
            }
            Err(_) => ticket["state"] = json!("deleted"),
        }
    }
    if let (Some(name), Some(memory)) = (&item.memory, out.get_mut("memory")) {
        // A yes or no about the hold, never the text: a held candidate is not read past the owner's routes (memory.md section 11.1).
        memory["status"] = json!(if cap.memory.is_held(name) {
            "candidate"
        } else if cap.memory.get(name).is_some() {
            "accepted"
        } else {
            "gone"
        });
    }
    out
}

/// Where the project's name leads: `None` is the Inbox.
async fn folder_of(cap: &Capture, name: Option<&str>) -> ApiResult<Option<String>> {
    let Some(name) = name.filter(|n| !n.eq_ignore_ascii_case("inbox")) else { return Ok(None) };
    let projects = cap.world.projects().await;
    match projects.iter().find(|p| p.name == name) {
        Some(p) => Ok(Some(p.path.clone())),
        None => Err(bad_request(format!("no project named '{name}': one of Inbox, {}", projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")))),
    }
}

/// The provider that sees the text must have been shown to the owner (extension.md section 5.3).
fn check_brain(cap: &Capture, c: &Checked) -> ApiResult<()> {
    if !c.action.starts_a_turn() {
        return Ok(());
    }
    let brain = cap.world.brain().ok_or_else(|| HttpError(StatusCode::CONFLICT, "conflict", "no chat model is set: pick one in Settings -> Models".into()))?;
    if !brain.local && c.seen_by.as_deref() != Some(brain.provider_id.as_str()) {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "confirm_provider",
            format!("this text would go to {} ({}): show it to the owner and send again with seenBy \"{}\"", brain.provider, brain.provider_id, brain.provider_id),
        ));
    }
    Ok(())
}

fn make_ticket(cap: &Capture, c: &Checked, folder: Option<String>) -> ApiResult<crate::tickets::Ticket> {
    let input = Create {
        project: folder,
        title: c.title.clone(),
        description: compose::description(c, crate::tickets::MAX_DESCRIPTION),
        state: Some(State::Backlog),
        priority: None,
        labels: c.labels.clone(),
        parent: None,
        links: links_of(c),
        assignee: None,
        done_when: vec![],
        kind: None,
        context: None,
        answers: vec![],
    };
    cap.tickets.create(input, By::Owner).map_err(ticket_error)
}

/// A conversation in the project whose first message is the owner's note and the capture as untrusted content. A normal turn.
async fn converse(cap: &Capture, c: &Checked, folder: Option<&str>, ticket: Option<&str>) -> ApiResult<String> {
    let store = cap.agent.store();
    let meta = store.create(&c.title).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")))?;
    let id = meta.id.clone();
    let undo = |e: HttpError| async {
        let _ = cap.agent.delete_session(&id).await;
        e
    };
    if let Some(folder) = folder {
        match crate::project_api::check(folder).await {
            Ok(path) => {
                if let Err(e) = crate::project_api::create_in(store, meta, path).await {
                    return Err(undo(e).await);
                }
            }
            Err(e) => return Err(undo(e).await),
        }
    }
    let mut opts = TurnOpts::default();
    if let Some(bytes) = c.image.clone() {
        match store.put_image(&id, bytes).await {
            Ok(image) => opts.images = vec![image],
            Err(e) => return Err(undo(crate::api::images::http_error(e)).await),
        }
    }
    let words = if !c.note.is_empty() {
        c.note.clone()
    } else {
        match ticket {
            Some(key) => format!("Start on {key}: {}", c.title),
            None => c.title.clone(),
        }
    };
    let text = format!("{words}\n\n{}", compose::model_block(c));
    match cap.agent.send_with(&id, text, Via::Text, opts).await {
        Ok(SendOutcome::Started { .. }) | Ok(SendOutcome::Queued) => Ok(id),
        Err(e) => {
            let err = match e.downcast_ref::<kagent_core::agent::vision::Refused>() {
                Some(refused) => HttpError(StatusCode::CONFLICT, "refused", refused.0.clone()),
                None => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")),
            };
            Err(undo(err).await)
        }
    }
}

fn slug(title: &str) -> String {
    let s: String = title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    s.chars().take(30).collect::<String>().trim_matches('-').to_string()
}

/// The candidate file of a capture (extension.md section 7), HELD until the owner accepts it (memory.md section 11.1). Written with
/// `SaveMode::Create`: a name that exists (the same capture, an accepted memory, another held one) is never written over, and the
/// capture answers that name.
fn make_candidate(cap: &Capture, c: &Checked) -> ApiResult<String> {
    let digest = Sha256::digest(format!("{}\n{}", c.url, compose::body(c)).as_bytes());
    let hex: String = digest.iter().take(3).map(|b| format!("{b:02x}")).collect();
    let name = format!("web-{}-{hex}", slug(&c.title)).replace("web--", "web-");
    // Where it came from stays with it, accepted or not (memory.md section 11): a model reads "captured from the web page <url>",
    // never "written by the owner".
    let full: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let origin = Origin { from: BROWSER.into(), path: c.url.clone(), hash: format!("sha256:{full}"), at: Utc::now() };
    let new = NewMemory { name: name.clone(), description: c.title.clone(), r#type: MemoryType::Reference, body: compose::memory_body(c, MEMORY_CHARS), source: MemorySource::Capture, project: None, origin: Some(origin) };
    match cap.memory.save(&new, None, SaveMode::Create) {
        Ok(_) | Err(MemoryError::Exists(_)) => Ok(name),
        Err(MemoryError::Invalid(m)) if m.contains("looks like") => Err(HttpError(StatusCode::UNPROCESSABLE_ENTITY, "refused", m)),
        Err(MemoryError::Invalid(m)) => Err(bad_request(m)),
        Err(e @ (MemoryError::Full | MemoryError::Waiting)) => Err(HttpError(StatusCode::CONFLICT, "conflict", e.to_string())),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())),
    }
}

/// Carry out a checked capture of `key`. `Ok((item, fresh))`: `fresh` is false for a retry that found its first answer.
pub async fn run(cap: &Capture, key: &KeyView, c: Checked) -> ApiResult<(Item, bool)> {
    if let Some(client) = c.client_id.as_deref() {
        if let Some(first) = cap.items.by_client(&key.id, client) {
            return Ok((first, false));
        }
    }
    let folder = folder_of(cap, c.project.as_deref()).await?;
    check_brain(cap, &c)?;
    let mut item = Item { id: format!("c_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]), key_id: key.id.clone(), action: c.action.word().into(), created_at: Utc::now(), ticket: None, conversation: None, memory: None, client_id: c.client_id.clone() };
    match c.action {
        Action::Ticket => item.ticket = Some(make_ticket(cap, &c, folder)?.key),
        Action::Remember => item.memory = Some(make_candidate(cap, &c)?),
        Action::Ask | Action::TicketAndStart => {
            let ticket = if c.action == Action::TicketAndStart { Some(make_ticket(cap, &c, folder.clone())?) } else { None };
            match converse(cap, &c, folder.as_deref(), ticket.as_ref().map(|t| t.key.as_str())).await {
                Ok(id) => {
                    if let Some(t) = &ticket {
                        let mut links = t.links.clone();
                        links.push(Link { kind: LinkKind::Conversation, value: id.clone(), label: String::new() });
                        let update = crate::tickets::Update { links: Some(links), ..Default::default() };
                        if let Err(e) = cap.tickets.update(&t.key, update, By::Owner) {
                            tracing::warn!("capture: the conversation could not be linked to {}: {}", t.key, e.message());
                        }
                    }
                    item.ticket = ticket.map(|t| t.key);
                    item.conversation = Some(id);
                }
                Err(e) => {
                    if let Some(t) = &ticket {
                        let _ = cap.tickets.delete(&t.key);
                    }
                    return Err(e);
                }
            }
        }
    }
    if let Err(e) = cap.items.add(item.clone()) {
        tracing::warn!("capture: the record could not be kept: {e}");
    }
    Ok((item, true))
}
