//! Maximize and restore the frameless main window from its page (shell.md section 10.9): `POST /api/ui/window {maximize}`.
//! The window manager does it (a KWin script on KDE, `wmctrl` elsewhere); the page only asks.

use kagent_core::platform::{desktop, Desktop};
use kagent_core::tools::exec::exec;
use serde_json::Value;

use super::{ctx, watch, AppWindows, Mode};

/// What a `maximize` field asks for (pure, tested): `Some(Some(on))` for true or false, `Some(None)` for "toggle", `None` for
/// anything else (refused).
pub fn parse(v: &Value) -> Option<Option<bool>> {
    match v {
        Value::Bool(b) => Some(Some(*b)),
        Value::String(s) if s == "toggle" => Some(None),
        _ => None,
    }
}

/// Why a maximize is not done (pure, tested): only the main window is maximized.
pub fn refusal(mode: Mode) -> Option<&'static str> {
    (mode != Mode::Full).then_some("only the main window is maximized")
}

/// The KWin script that maximizes or restores KAgent's window (pure, tested): fixed text, the class as a JSON string and a bool.
pub fn kwin_maximize_script(on: bool) -> String {
    format!(
        "{}var list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) {{\n  var w = list[i];\n  if (kagentMine(w)) w.setMaximize({on}, {on});\n}}\n",
        watch::mine()
    )
}

/// The KWin script that minimizes KAgent's window (pure, tested). It stays in the taskbar, which brings it back.
pub fn kwin_minimize_script() -> String {
    format!("{}var list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) {{\n  var w = list[i];\n  if (kagentMine(w)) w.minimized = true;\n}}\n", watch::mine())
}

impl AppWindows {
    /// Minimize the main window (the browser's window cannot do it from its page). Its mode stays: it is not hidden in the tray.
    pub async fn minimize(&self) -> Result<(), &'static str> {
        if self.current_mode() != Mode::Full {
            return Err("only the main window is minimized");
        }
        // A test never changes the desktop it runs on.
        if cfg!(test) {
            return Ok(());
        }
        let c = ctx();
        if desktop() == Desktop::Kde {
            kagent_core::tools::apps::run_kwin_script(&c, &kwin_minimize_script()).await.map_err(|_| "the window manager did not answer")?;
        } else {
            let id = self.window_id_cached().await.ok_or("the window was not found")?;
            exec(&c, &["xdotool", "windowminimize", &id]).run().await.map_err(|_| "xdotool is not installed")?;
        }
        Ok(())
    }

    /// Whether the window manager has the window maximized now (`_NET_WM_STATE`); the daemon's flag when that cannot be read.
    pub async fn maximized_now(&self) -> bool {
        if cfg!(test) {
            return self.is_maximized();
        }
        let Some(id) = self.window_id_cached().await else { return self.is_maximized() };
        let read = tokio::task::spawn_blocking(move || crate::rounded::maximized(&id)).await.ok().flatten();
        read.unwrap_or_else(|| self.is_maximized())
    }

    /// Maximize (`Some(true)`), restore (`Some(false)`) or toggle (`None`) the main window. Returns the state asked for.
    pub async fn maximize(&self, want: Option<bool>) -> Result<bool, &'static str> {
        if let Some(why) = refusal(self.current_mode()) {
            return Err(why);
        }
        let on = match want {
            Some(on) => on,
            None => !self.maximized_now().await,
        };
        // A test never changes the desktop it runs on.
        if !cfg!(test) {
            let c = ctx();
            if desktop() == Desktop::Kde {
                let _ = kagent_core::tools::apps::run_kwin_script(&c, &kwin_maximize_script(on)).await;
            } else if let Some(id) = self.window_id_cached().await {
                let state = if on { "add,maximized_vert,maximized_horz" } else { "remove,maximized_vert,maximized_horz" };
                let _ = exec(&c, &["wmctrl", "-i", "-r", &id, "-b", state]).run().await;
            }
        }
        self.set_maximized(on);
        self.bump();
        Ok(on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_body_says_maximize_restore_or_toggle_and_nothing_else() {
        assert_eq!(parse(&json!(true)), Some(Some(true)));
        assert_eq!(parse(&json!(false)), Some(Some(false)));
        assert_eq!(parse(&json!("toggle")), Some(None));
        for bad in [json!("yes"), json!(1), json!(null), json!({"on": true})] {
            assert_eq!(parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_script_maximizes_only_the_app_window_and_holds_only_fixed_text() {
        let on = kwin_maximize_script(true);
        assert!(on.contains("if (kagentMine(w)) w.setMaximize(true, true);"), "{on}");
        assert!(on.contains(&format!(r#"String(w.resourceClass) === "{}" && String(w.windowRole) === "pop-up""#, crate::appwin::class())), "{on}");
        assert!(kwin_maximize_script(false).contains("w.setMaximize(false, false);"));
    }

    #[tokio::test]
    async fn only_the_main_window_is_minimized_and_it_stays_in_the_taskbar() {
        let s = kwin_minimize_script();
        assert!(s.contains("if (kagentMine(w)) w.minimized = true;") && !s.contains("skipTaskbar"), "{s}");
        let d = tempfile::tempdir().unwrap();
        let w = AppWindows::new(d.path(), 7878);
        assert!(w.minimize().await.is_err(), "hidden");
        *w.mode.lock().unwrap() = Mode::Full;
        assert_eq!(w.minimize().await, Ok(()));
        assert_eq!(w.current_mode(), Mode::Full, "not hidden in the tray");
    }

    #[tokio::test]
    async fn only_the_main_window_is_maximized_and_toggle_follows_the_state() {
        let d = tempfile::tempdir().unwrap();
        let w = AppWindows::new(d.path(), 7878);
        assert_eq!(w.maximize(Some(true)).await, Err("only the main window is maximized"), "hidden");
        *w.mode.lock().unwrap() = Mode::Compact;
        assert_eq!(w.maximize(None).await, Err("only the main window is maximized"), "the widget");
        assert!(!w.is_maximized(), "a refusal changes nothing");
        *w.mode.lock().unwrap() = Mode::Full;
        assert_eq!(w.maximize(None).await, Ok(true), "toggle from restored");
        assert!(w.is_maximized());
        assert_eq!(w.maximize(None).await, Ok(false), "toggle from maximized");
        assert_eq!(w.maximize(Some(false)).await, Ok(false), "restore of a restored window stays restored");
        // The desktop maximized it (a key, the window manager): the next toggle restores.
        w.set_maximized(true);
        assert_eq!(w.maximize(None).await, Ok(false));
    }

    #[tokio::test]
    async fn the_maximize_call_needs_the_token_and_answers_the_state() {
        use axum::{extract::State, routing::post, Json, Router};
        use std::sync::Arc;
        let d = tempfile::tempdir().unwrap();
        let w = Arc::new(AppWindows::new(d.path(), 7878));
        *w.mode.lock().unwrap() = Mode::Full;
        let routes: Router<Arc<AppWindows>> = Router::new().route(
            "/ui/window",
            post(|State(w): State<Arc<AppWindows>>, Json(body): Json<Value>| async move { crate::ui::http::maximize_for(&w, &body["maximize"]).await }),
        );
        let app = crate::server::guard_api(routes, Arc::new("tok".to_string())).with_state(w.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = format!("http://{addr}/ui/window");
        let http = reqwest::Client::new();
        let toggle = json!({"maximize": "toggle"});
        assert_eq!(http.post(&url).json(&toggle).send().await.unwrap().status(), 401, "no token: refused");
        assert!(!w.is_maximized(), "a refused call changed nothing");
        let ask = |body: Value| http.post(&url).bearer_auth("tok").json(&body).send();
        assert_eq!(ask(toggle.clone()).await.unwrap().json::<Value>().await.unwrap(), json!({"ok": true, "maximized": true}));
        assert_eq!(ask(toggle).await.unwrap().json::<Value>().await.unwrap(), json!({"ok": true, "maximized": false}));
        let bad = ask(json!({"maximize": "yes"})).await.unwrap().json::<Value>().await.unwrap();
        assert_eq!(bad["ok"], false);
        *w.mode.lock().unwrap() = Mode::Compact;
        assert_eq!(ask(json!({"maximize": true})).await.unwrap().json::<Value>().await.unwrap(), json!({"ok": false, "error": "only the main window is maximized"}));
    }
}
