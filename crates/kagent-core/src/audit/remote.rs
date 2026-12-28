//! The Paired device behind what runs now (remote.md sections 6.2 and 13). The daemon's door puts a remote request in `scope`; a turn
//! keeps the device of the message that started it (`agent/spawn.rs`), because a task of its own does not inherit the scope.

use std::future::Future;

use serde::Serialize;
use serde_json::{json, Value};

use super::AuditKind;

/// A request that came through the Gateway: which Paired device, and in which Remote session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOrigin {
    pub device: String,
    pub name: String,
    pub remote_session: Option<String>,
}

tokio::task_local! {
    static BEHIND: Option<RemoteOrigin>;
}

/// The device behind the running code; `None`: the machine itself.
pub fn current() -> Option<RemoteOrigin> {
    BEHIND.try_with(Clone::clone).ok().flatten()
}

/// Run `f` with `origin` behind it.
pub async fn scope<F: Future>(origin: Option<RemoteOrigin>, f: F) -> F::Output {
    BEHIND.scope(origin, f).await
}

/// Name on the record of an approval card the device that answered it (`by`), which may be another than the one behind the turn.
pub fn answered(data: &mut Value, by: Option<RemoteOrigin>) {
    if let Some(by) = by {
        data["remote"] = json!(by);
        // No card that needs a Step-up is allowed without one, and there is none yet (remote.md section 9).
        data["stepUp"] = json!(false);
    }
}

/// `data` with the device behind it, for the kinds that carry one.
pub(super) fn stamp(kind: AuditKind, mut data: Value) -> Value {
    let carries = match kind {
        AuditKind::ToolCall | AuditKind::Change | AuditKind::Undo | AuditKind::Worklog => true,
        // The record of a card names who answered (`answered`), never who started the turn.
        AuditKind::Approval => data.get("requestId").is_none(),
        _ => false,
    };
    if !carries || !data.is_object() || data.get("remote").is_some() {
        return data;
    }
    match current() {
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
        RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), remote_session: Some("rs_5e6f7a8b".into()) }
    }

    #[tokio::test]
    async fn a_record_names_the_device_only_inside_its_scope() {
        let record = || json!({"tool": "shell"});
        assert_eq!(stamp(AuditKind::ToolCall, record()), record(), "the machine itself: the record is as it always was");
        scope(Some(phone()), async {
            for kind in [AuditKind::ToolCall, AuditKind::Change, AuditKind::Undo, AuditKind::Worklog] {
                assert_eq!(stamp(kind, record())["remote"], json!({"device": "d_1a2b3c4d", "name": "Pixel", "remoteSession": "rs_5e6f7a8b"}), "{kind:?}");
            }
            assert_eq!(stamp(AuditKind::Alert, record()), record());
            assert_eq!(stamp(AuditKind::Approval, record())["stepUp"], false);
            assert!(tokio::spawn(async { current() }).await.unwrap().is_none(), "a task of its own does not inherit it");
        })
        .await;
        assert!(current().is_none());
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
