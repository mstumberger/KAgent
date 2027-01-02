//! The Paired device behind what runs now (remote.md sections 6.2 and 13). The daemon's door puts a remote request in `scope`; a turn
//! keeps the device of the message that started it (`agent/spawn.rs`), because a task of its own does not inherit the scope.

use std::future::Future;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::AuditKind;

/// Why work stopped, as its conversation and its run say it (remote.md section 10.2).
pub const REVOKED: &str = "the phone that started this was revoked";

/// Names the work that is stopped by who started it.
pub type Pick<'a> = &'a (dyn Fn(Option<&RemoteOrigin>) -> bool + Send + Sync);

/// How long a Paired device may be here (remote.md section 10): it ends once, when the device is revoked or the Gateway key ends, and never
/// begins again. Whoever starts work for a device writes the work down first and asks `is_over` then: the end comes before the search for
/// that work, so one of the two sees the other.
#[derive(Debug, Clone, Default)]
pub struct Stay(CancellationToken);

impl Stay {
    pub fn end(&self) {
        self.0.cancel();
    }

    pub fn is_over(&self) -> bool {
        self.0.is_cancelled()
    }

    pub async fn over(&self) {
        self.0.cancelled().await;
    }
}

/// Who a device is does not depend on how long it may be here.
impl PartialEq for Stay {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Stay {}

/// A request that came through the Gateway: which Paired device, and in which Remote session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOrigin {
    pub device: String,
    pub name: String,
    pub remote_session: Option<String>,
    #[serde(skip)]
    pub stay: Stay,
    /// This request, or this answer to a card, came with a checked Step-up: for the audit record, it permits nothing. Work that goes on
    /// after the request does not have it (`current`).
    #[serde(skip)]
    pub step_up: bool,
}

tokio::task_local! {
    static BEHIND: Option<RemoteOrigin>;
    /// The card of the running tool call was answered by the owner's own click, or by a phone's Step-up (`answered_call`).
    static CLICKED: bool;
    /// The device whose words are in what is being sent, when the work itself is of the machine (`with_words`).
    static WORDS: Option<RemoteOrigin>;
}

fn behind() -> Option<RemoteOrigin> {
    BEHIND.try_with(Clone::clone).ok().flatten()
}

/// The device behind the running code; `None`: the machine itself. A Step-up is for one request, so whoever keeps this does not keep it.
pub fn current() -> Option<RemoteOrigin> {
    behind().map(|by| RemoteOrigin { step_up: false, ..by })
}

/// The device whose words are in what the running code sends: the one behind it, else the one `with_words` names.
pub fn words() -> Option<RemoteOrigin> {
    current().or_else(|| WORDS.try_with(Clone::clone).ok().flatten())
}

/// Run `f`, which passes on text that words of `by` are in. The work stays whose it was: a revoke of `by` does not stop it.
pub async fn with_words<F: Future>(by: Option<RemoteOrigin>, f: F) -> F::Output {
    WORDS.scope(by, f).await
}

/// `by` wrote into work that others started; each device is kept once.
pub fn join(joined: &mut Vec<RemoteOrigin>, by: Option<RemoteOrigin>) {
    if let Some(by) = by {
        if !joined.iter().any(|j| j.device == by.device && j.stay.is_over() == by.stay.is_over()) {
            joined.push(by);
        }
    }
}

/// The device that stands behind the calls of work these wrote into: one that is out before all others, else the last.
pub fn of_words(joined: &[RemoteOrigin]) -> Option<RemoteOrigin> {
    joined.iter().find(|by| by.stay.is_over()).or(joined.last()).cloned()
}

/// Whether a device is behind the running code and neither its request nor the card of the running tool call came with a Step-up: what is
/// done here is what an unsigned word of a phone may do (section 9.2). Never for the machine itself.
pub fn unsigned() -> bool {
    behind().is_some_and(|by| !by.step_up)
}

/// Run a tool call whose card was answered: `signed` when it was by a Step-up, or by the owner's click at the machine.
pub async fn answered_call<F: Future>(signed: bool, f: F) -> F::Output {
    CLICKED.scope(signed, scope(behind().map(|by| RemoteOrigin { step_up: by.step_up || signed, ..by }), f)).await
}

/// Whether the card of the running tool call was answered by the owner's own click at the machine, or by a phone's Step-up. Not for a call
/// that raised no card, nor for a yes by voice, by Telegram or by a rule.
pub fn clicked() -> bool {
    CLICKED.try_with(|c| *c).unwrap_or(false)
}

/// Whether work of `by` may not begin, or go on: its device is out. Never for the machine itself.
pub fn is_out(by: &Option<RemoteOrigin>) -> bool {
    by.as_ref().is_some_and(|by| by.stay.is_over())
}

/// Run `f` with `origin` behind it.
pub async fn scope<F: Future>(origin: Option<RemoteOrigin>, f: F) -> F::Output {
    BEHIND.scope(origin, f).await
}

/// `scope` for code that does not wait: a task of a blocking thread inherits no scope either.
pub fn scope_blocking<T>(origin: Option<RemoteOrigin>, f: impl FnOnce() -> T) -> T {
    BEHIND.sync_scope(origin, f)
}

/// Name on the record of an approval card the device that answered it (`by`), which may be another than the one behind the turn.
pub fn answered(data: &mut Value, by: Option<RemoteOrigin>) {
    if let Some(by) = by {
        data["remote"] = json!(by);
        data["stepUp"] = json!(by.step_up);
    }
}

/// `data` with the device behind it, for the kinds that carry one.
pub(super) fn stamp(kind: AuditKind, mut data: Value) -> Value {
    let carries = match kind {
        AuditKind::ToolCall | AuditKind::ToolStart | AuditKind::Change | AuditKind::Undo | AuditKind::Worklog | AuditKind::Seccheck => true,
        // The record of a card names who answered (`answered`), never who started the turn.
        AuditKind::Approval => data.get("requestId").is_none(),
        _ => false,
    };
    if !carries || !data.is_object() || data.get("remote").is_some() {
        return data;
    }
    match behind() {
        Some(by) if kind == AuditKind::Approval => answered(&mut data, Some(by)),
        Some(by) => data["remote"] = json!(by),
        None => {}
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone() -> RemoteOrigin {
        RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), remote_session: Some("rs_5e6f7a8b".into()), ..Default::default() }
    }

    #[tokio::test]
    async fn a_record_names_the_device_only_inside_its_scope() {
        let record = || json!({"tool": "shell"});
        assert_eq!(stamp(AuditKind::ToolCall, record()), record(), "the machine itself: the record is as it always was");
        scope(Some(phone()), async {
            for kind in [AuditKind::ToolCall, AuditKind::ToolStart, AuditKind::Change, AuditKind::Undo, AuditKind::Worklog] {
                assert_eq!(stamp(kind, record())["remote"], json!({"device": "d_1a2b3c4d", "name": "Pixel", "remoteSession": "rs_5e6f7a8b"}), "{kind:?}");
            }
            assert_eq!(stamp(AuditKind::Alert, record()), record());
            assert_eq!(stamp(AuditKind::Approval, record())["stepUp"], false);
            assert!(tokio::spawn(async { current() }).await.unwrap().is_none(), "a task of its own does not inherit it");
            let by = current();
            assert_eq!(tokio::task::spawn_blocking(move || scope_blocking(by, current)).await.unwrap(), Some(phone()));
        })
        .await;
        assert!(current().is_none());
        scope(Some(RemoteOrigin { step_up: true, ..phone() }), async {
            assert_eq!(stamp(AuditKind::Approval, record())["stepUp"], true, "what the request itself allowed");
            assert!(!current().unwrap().step_up, "what it starts has no Step-up");
            assert!(!unsigned());
        })
        .await;
        assert!(!unsigned(), "the machine itself");
        scope(Some(phone()), async {
            assert!(unsigned());
            answered_call(false, async { assert!(unsigned()) }).await;
            answered_call(true, async {
                assert!(!unsigned() && !current().unwrap().step_up);
                assert!(scope(current(), async { unsigned() }).await, "what the call starts is not signed");
            })
            .await;
            assert!(unsigned(), "only that call");
        })
        .await;
        answered_call(true, async { assert!(current().is_none()) }).await;
    }

    #[tokio::test]
    async fn a_card_names_who_answered_it_and_not_who_started_the_turn() {
        let card = || json!({"requestId": "r1", "decision": "allowOnce"});
        scope(Some(phone()), async { assert_eq!(stamp(AuditKind::Approval, card()), card(), "answered at the window") }).await;
        let mut by_phone = card();
        answered(&mut by_phone, Some(phone()));
        assert_eq!((by_phone["remote"]["device"].as_str(), by_phone["stepUp"].as_bool()), (Some("d_1a2b3c4d"), Some(false)));
    }
}
