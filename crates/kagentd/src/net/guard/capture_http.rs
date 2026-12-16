//! The owner's capture card (docs/specs/network-guard.md section 24.6): what it offers, and the capture itself through the root helper.
//! Relative to `/api` and behind `server::guard_api`: the owner's token only, an agent token is refused there (S-30). The daemon never
//! opens a packet socket (S-28): the helper captures, the daemon reads its answer again (`net_capture_read`) and sends only typed fields.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use kagent_core::tools::net_capture::{self, NAME};
use kagent_core::tools::privinfo::{self, HelperState};

use crate::AppState;

fn fail(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": {"code": code, "message": message}}))).into_response()
}

/// GET `/netguard/capture`: the interfaces (the default route's first), whether the installed helper can capture, the reinstall lines.
pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    let ctx = crate::root_api::helper_ctx(&st);
    let status = st.services.priv_client.status();
    let state = privinfo::helper_state(&ctx).await;
    let can = matches!(&state, HelperState::Known { ops, .. } if ops.iter().any(|o| o == NAME));
    let (supports, note) = match &state {
        HelperState::Unknown(why) => (None, why.clone()),
        _ if can => (Some(true), String::new()),
        _ => (Some(false), "the installed root helper is older than this KAgent and cannot capture: the owner reinstalls it".to_string()),
    };
    let default = net_capture::default_interface();
    let mut names = net_capture::interfaces();
    if let Some(d) = &default {
        names.sort_by_key(|n| n != d);
    }
    let interfaces: Vec<Value> = names.iter().map(|n| json!({"name": kagent_core::tools::net_capture_read::clean_iface(n), "default": Some(n) == default.as_ref()})).collect();
    Json(json!({
        "interfaces": interfaces,
        "helper": {"status": status, "supports": supports, "note": note},
        "maxSeconds": net_capture::MAX_SECONDS,
        "commands": privinfo::owner_commands(&privinfo::source_dir())["reinstall"],
    }))
    .into_response()
}

/// POST `/netguard/capture` `{iface, seconds, kind}`: the owner's click on the card's confirm is the approval. One capture at a time.
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let op = match net_capture::request(&body, &net_capture::interfaces(), net_capture::default_interface()) {
        Ok(op) => op,
        Err(why) => return fail(StatusCode::BAD_REQUEST, "refused", &why),
    };
    let Ok(_one) = ONE.try_lock() else {
        return fail(StatusCode::CONFLICT, "busy", "a capture is running: wait for its answer");
    };
    let ctx = crate::root_api::helper_ctx(&st);
    match net_capture::run(&ctx, &op).await {
        Ok(c) => {
            // Only the counts reach the log, never a name or an address.
            tracing::info!("capture by the owner: {} on {} for {} s, {} records", c.kind, c.iface, c.seconds, c.records());
            Json(c.to_json()).into_response()
        }
        Err(why) if why.contains("older than this KAgent") || why.starts_with("the root helper refused") => fail(StatusCode::BAD_REQUEST, "refused", &why),
        Err(why) => fail(StatusCode::BAD_GATEWAY, "helper", &why),
    }
}

#[cfg(test)]
mod tests {
    /// The daemon never captures (S-28): no packet socket, no raw socket, no capture library and no raw-network capability anywhere in the sources of
    /// the daemon, its core and its providers. Only the root helper (`kagent-priv`) has them.
    #[test]
    fn the_daemon_opens_no_packet_socket() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let words = kagent_core::tools::net_capture::packet_socket_words();
        let mut seen = 0;
        let mut stack: Vec<std::path::PathBuf> = ["kagentd/src", "kagent-core/src", "kagent-providers/src", "kagentd/Cargo.toml", "kagent-core/Cargo.toml", "kagent-providers/Cargo.toml"].iter().map(|p| root.join(p)).collect();
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                stack.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            seen += 1;
            for w in &words {
                assert!(!text.contains(w.as_str()), "{} holds `{w}`: the daemon never opens a packet socket (network-guard.md S-28)", p.display());
            }
            // Nor through the libc crate or a raw syscall of its own.
            assert!(!text.contains(&format!("{}::socket(", "libc")) && !text.contains(&format!("{}socket", "SYS_")), "{}", p.display());
        }
        assert!(seen > 500, "the walk read the sources ({seen} files)");
        // The helper does have them: the test would find them there.
        let helper = std::fs::read_to_string(root.join("kagent-priv/src/packet.rs")).unwrap();
        assert!(words.iter().any(|w| helper.contains(w.as_str())), "the words are the ones a packet socket needs");
    }

    /// The tool's fence is the network guard's own.
    #[test]
    fn the_capture_is_fenced_like_every_network_tool() {
        assert_eq!(kagent_core::tools::net_capture::FENCE, crate::net::guard::clean::FENCE);
    }
}
