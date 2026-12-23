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

    /// Why the load test of `id` must not run now, when another llama-server holds graphics memory and what is free is less than the model's
    /// file (13F.9, condition 5: the router never fights a foreign server for the cards in silence). Fresh facts, never the request's.
    async fn load_test_room(&self, id: &str) -> Option<String> {
        let (foreign, _) = self.foreign_view().await;
        let held = super::machine::held_mb(&foreign);
        if held == 0 {
            return None;
        }
        let rows = self.router.st.lock().unwrap().rows.clone();
        let need = crate::local_models::router_presets::size_mb(&rows.iter().find(|r| r.id == id)?.path);
        let free = self.graphics_free_mb().await;
        (free < need).then(|| format!("a llama-server that is not KAgent's holds {} of graphics memory and {} are free: the load test needs about {}, so it was not run", super::detect::gb(held), super::detect::gb(free), super::detect::gb(need)))
    }

    /// Steps after the install. Never fails the setup: the build is in place; the report says what did not work.
    pub(super) async fn finish_setup(self: &std::sync::Arc<Self>, build: &Build, had_router: bool, finish: Option<Finish>) -> Value {
        let at_start = finish.as_ref().is_some_and(|f| f.router_at_start);
        let mut report = json!({"build": {"tag": build.tag, "backend": build.backend}, "router": null, "loadTest": null, "routerAtStart": false, "note": null});
        // `None` while the router did not start from the new build; then whether the load test is no failure (passed, or skipped for a stated reason).
        let mut test_ok: Option<bool> = None;
        match self.ensure_router().await {
            Err(why) => report["router"] = json!({"state": "failed", "why": shown(&why, 300)}),
            Ok(_) => {
                report["router"] = json!({"state": "running"});
                report["loadTest"] = match self.load_test_pick() {
                    None => json!({"result": "skipped", "model": null, "why": NO_MODEL}),
                    Some(id) => match self.load_test_room(&id).await {
                        Some(why) => json!({"result": "skipped", "model": id, "why": why}),
                        None => match crate::local_models::migrate::apply_router::load_test(self, &id, true).await {
                            Ok(()) => json!({"result": "passed", "model": id, "why": null}),
                            Err(why) => json!({"result": "failed", "model": id, "why": shown(&why, 300)}),
                        },
                    },
                };
                test_ok = Some(report["loadTest"]["result"] != "failed");
            }
        }
        let mut kept_up = false;
        if at_start {
            let host = finish.as_ref().map(|f| f.host.clone());
            match (test_ok, host) {
                (Some(true), Some(host)) => match host.set_router_at_start().await {
                    Ok(()) => {
                        report["routerAtStart"] = json!(true);
                        kept_up = true;
                    }
                    Err(why) => report["note"] = json!(format!("models.routerAtStart could not be turned on: {}", shown(&why, 200))),
                },
                (Some(_), _) => report["note"] = json!("models.routerAtStart was left as it was: the load test failed, so KAgent's router is not started with the daemon"),
                (None, _) => report["note"] = json!("models.routerAtStart was left as it was: KAgent's router did not start from the new build"),
            }
        }
        // A router the setup started only for the test goes back to what it was: stopped, unless the owner wants it up.
        if test_ok.is_some() && !had_router && !kept_up {
            self.stop_router().await;
        }
        report
    }
}
