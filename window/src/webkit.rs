//! The WebKitGTK side of the window (Linux): the media settings voice needs and the permission handler. Every decision is
//! `policy.rs`; this file only maps WebKit's request types onto it.

use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};

use crate::policy::{self, Origin, Permission};

/// Media streams on (the page's `getUserMedia`), audio without a click (Listen from the tray starts voice in a page nobody
/// clicked), WebRTC off (the page uses none). `mock_capture`: WebKit's fake microphone, for the checks without hardware.
pub fn configure(wv: &webkit2gtk::WebView, origin: Origin, mock_capture: bool) {
    if let Some(s) = WebViewExt::settings(wv) {
        s.set_enable_media_stream(true);
        s.set_enable_webaudio(true);
        s.set_media_playback_requires_user_gesture(false);
        s.set_enable_webrtc(false);
        s.set_enable_mock_capture_devices(mock_capture);
        s.set_enable_developer_extras(false);
    }
    wv.connect_permission_request(move |wv, req| {
        let page = wv.uri().map(|u| u.to_string()).unwrap_or_default();
        let asked = kind(req);
        let allowed = policy::allow(&origin, &page, asked);
        crate::event(&serde_json::json!({"ev": "permission", "asked": format!("{asked:?}"), "allowed": allowed}));
        if allowed {
            req.allow();
        } else {
            req.deny();
        }
        // Handled: WebKit asks nobody else.
        true
    });
}

fn kind(req: &webkit2gtk::PermissionRequest) -> Permission {
    use glib::prelude::Cast;
    match req.downcast_ref::<UserMediaPermissionRequest>() {
        Some(m) if m.is_for_audio_device() && !m.is_for_video_device() => Permission::Microphone,
        Some(_) => Permission::Camera,
        None => Permission::Other,
    }
}
