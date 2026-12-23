//! The end of a setup (local-models.md section 13F.9): with the build in place, KAgent's router starts with it (the lookup checks the
//! build again, 13F.12 condition 3), one small model is loaded and asked for one token, and `models.routerAtStart` is turned on only when
//! the owner ticked it. What the build or the router printed is data: scrubbed, one line, cut.

use serde_json::{json, Value};

use super::detect::shown;
use super::install::Build;
use super::Finish;
use crate::local_models::LocalModels;

/// What the load test says when the library holds no model yet.
pub const NO_MODEL: &str = "no model in the library yet: the router was not tried with one";

impl LocalModels {
    /// The model the load test uses: the smallest chat model of the router's presets, or none.
    fn load_test_pick(&self) -> Option<String> {
        let rows = self.router.st.lock().unwrap().rows.clone();
        rows.into_iter().filter(|r| r.roles.contains(&"chat")).min_by_key(|r| crate::local_models::router_presets::size_mb(&r.path)).map(|r| r.id)
    }

    /// Steps after the install. Never fails the setup: the build is in place; the report says what did not work.
    pub(super) async fn finish_setup(self: &std::sync::Arc<Self>, build: &Build, had_router: bool, finish: Option<Finish>) -> Value {
        let at_start = finish.as_ref().is_some_and(|f| f.router_at_start);
        let mut report = json!({"build": {"tag": build.tag, "backend": build.backend}, "router": null, "loadTest": null, "routerAtStart": false, "note": null});
        match self.ensure_router().await {
            Err(why) => report["router"] = json!({"state": "failed", "why": shown(&why, 300)}),
            Ok(_) => {
                report["router"] = json!({"state": "running"});
                report["loadTest"] = match self.load_test_pick() {
                    None => json!({"result": "skipped", "model": null, "why": NO_MODEL}),
                    Some(id) => match crate::local_models::migrate::apply_router::load_test(self, &id, true).await {
                        Ok(()) => json!({"result": "passed", "model": id, "why": null}),
                        Err(why) => json!({"result": "failed", "model": id, "why": shown(&why, 300)}),
                    },
                };
                // A router the setup started only for the test goes back to what it was: stopped, unless the owner wants it up.
                if !had_router && !at_start {
                    self.stop_router().await;
                }
            }
        }
        if let Some(f) = finish.filter(|f| f.router_at_start) {
            match f.host.set_router_at_start().await {
                Ok(()) => report["routerAtStart"] = json!(true),
                Err(why) => report["note"] = json!(format!("models.routerAtStart could not be turned on: {}", shown(&why, 200))),
            }
        }
        report
    }
}
