//! What the page may call (shell.md section 10.12). The capability is a template (`capability/page.json`, outside the folder
//! the build loads, so a build alone grants the page nothing): the host fills in the daemon's origin, taken from the address of
//! its `open` line, and adds it at start. The page can then call exactly five commands of the main window, and only while it
//! is on `http://127.0.0.1:<port>` of that daemon: not another port, not `localhost`, not another scheme.

use crate::policy::Origin;

const TEMPLATE: &str = include_str!("../capability/page.json");

/// The capability for a page on `origin`.
pub fn page(origin: &Origin) -> String {
    TEMPLATE.replace("ORIGIN/*", &format!("{}/*", origin.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(port: u16) -> serde_json::Value {
        let o = Origin::of_daemon(&format!("http://127.0.0.1:{port}/?app#ticket=t")).unwrap();
        serde_json::from_str(&page(&o)).expect("the capability is JSON")
    }

    #[test]
    fn the_page_may_call_exactly_these_five_commands() {
        let v = parsed(7878);
        let mut got: Vec<&str> = v["permissions"].as_array().unwrap().iter().map(|p| p.as_str().expect("a plain permission, no scoped object")).collect();
        got.sort();
        assert_eq!(
            got,
            [
                "core:window:allow-is-maximized",
                "core:window:allow-minimize",
                "core:window:allow-start-dragging",
                "core:window:allow-start-resize-dragging",
                "core:window:allow-toggle-maximize",
            ],
            "no default set, no other window command, no event, app, webview or path command"
        );
    }

    #[test]
    fn it_holds_for_the_main_window_and_the_daemons_origin_only() {
        let v = parsed(4321);
        assert_eq!(v["windows"], serde_json::json!(["main"]));
        assert_eq!(v["remote"]["urls"], serde_json::json!(["http://127.0.0.1:4321/*"]));
        assert!(v.get("local").is_none() && v.get("webviews").is_none(), "{v}");
        assert!(!v["remote"]["urls"].to_string().contains("ORIGIN"), "the placeholder is filled in");
        let other = parsed(1);
        assert_ne!(other["remote"]["urls"], v["remote"]["urls"], "each daemon gets its own port");
    }

    #[test]
    fn no_capability_file_is_loaded_by_the_build() {
        // The build loads every file of `capabilities/`; the template lives in `capability/` so that a build grants nothing.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        assert!(!dir.exists() || std::fs::read_dir(dir).unwrap().next().is_none(), "a capability the build would load");
        let conf = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json")).unwrap();
        assert!(!conf.contains("capabilities"), "tauri.conf.json must not name capabilities");
    }
}
