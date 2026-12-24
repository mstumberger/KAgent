//! HTTP server: router, Host check, bearer auth, static web/dist.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post, put};
use axum::Router;
use serde_json::json;

use crate::api;
use crate::ws;
use crate::AppState;

/// Constant-time token compare (no early exit on mismatch).
pub fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn error_body(code: &str, message: impl Into<String>) -> String {
    json!({"error": {"code": code, "message": message.into()}}).to_string()
}

#[derive(Debug)]
pub struct HttpError(pub StatusCode, pub &'static str, pub String);

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (
            self.0,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body(self.1, self.2),
        )
            .into_response()
    }
}

pub type ApiResult<T> = Result<T, HttpError>;

pub fn bad_request(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_input", msg.into())
}
pub fn not_found(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::NOT_FOUND, "not_found", msg.into())
}

async fn host_check(req: Request, next: Next) -> Response {
    kagent_core::idle::activity_for_path(req.uri().path());
    let ok = req
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h == format!("127.0.0.1:{0}", crate::paths::port()) || h == format!("localhost:{0}", crate::paths::port()));
    if !ok {
        return (
            StatusCode::MISDIRECTED_REQUEST,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("misdirected", format!("Host header must be 127.0.0.1:{0} or localhost:{0}", crate::paths::port())),
        )
            .into_response();
    }
    next.run(req).await
}

/// How long a browser may keep a file of the page (`web/dist`). Build output under `/assets/` has its content's hash in
/// its name and never changes; everything else (the page itself) is checked with the server on every load, so a new
/// build is seen at the next reload. Without this the window kept showing the page of the build before.
pub(crate) fn page_cache_control(path: &str) -> Option<&'static str> {
    if ["/api/", "/ws", "/live"].iter().any(|p| path.starts_with(p)) {
        return None;
    }
    Some(if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" })
}

/// KAgent's pages are never inside another page's frame: a page that frames KAgent's could lay its own content over a button of it
/// (time-tracker.md section 13.7). The window, the widget and the browser show it as the top page; a widget of the page is a `srcdoc` frame,
/// which `frame-ancestors` does not govern.
pub(crate) const NO_FRAMING: &str = "frame-ancestors 'none'";

async fn page_cache(req: Request, next: Next) -> Response {
    let rule = page_cache_control(req.uri().path());
    let mut res = next.run(req).await;
    if let Some(rule) = rule {
        res.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static(rule));
    }
    res.headers_mut().insert(axum::http::header::CONTENT_SECURITY_POLICY, axum::http::HeaderValue::from_static(NO_FRAMING));
    res
}

/// The bearer check of every `/api` route. Only the daemon's own token passes it: a capture key (`capture/`) is not that token.
pub fn guard_api<S: Clone + Send + Sync + 'static>(routes: Router<S>, token: Arc<String>) -> Router<S> {
    routes.layer(middleware::from_fn_with_state(token, bearer_auth))
}

async fn bearer_auth(axum::extract::State(own): axum::extract::State<Arc<String>>, req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    match token {
        Some(t) if token_eq(t, &own) => next.run(req).await,
        // An agent token (`at_...`) is a real token of the daemon, for `/api/agent/*` only: here it is refused as such, not as unknown.
        Some(t) if t.starts_with("at_") => (
            StatusCode::FORBIDDEN,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("forbidden", "an agent token is for /api/agent/* only; this route is the owner's"),
        )
            .into_response(),
        _ => (
            StatusCode::UNAUTHORIZED,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("unauthorized", "missing or wrong bearer token"),
        )
            .into_response(),
    }
}

/// `{"error": {"code": "not_found"}}` for a path under `/api/` that no route has.
async fn api_not_found(req: Request) -> HttpError {
    not_found(format!("no such route: {} {}", req.method(), req.uri().path()))
}

/// The page: every path that is not a file of `dist` answers with its `index.html`, so `/settings/models` and
/// `/tickets/KA-1` open the window at that place (shell.md section 7).
fn with_web<S: Clone + Send + Sync + 'static>(app: Router<S>, dist: &std::path::Path) -> Router<S> {
    let index = dist.join("index.html");
    let serve_dir = tower_http::services::ServeDir::new(dist).fallback(tower_http::services::ServeFile::new(index));
    app.fallback_service(serve_dir).layer(middleware::from_fn(page_cache))
}

pub fn router(state: Arc<AppState>) -> Router {
    let api_routes = Router::new()
        .route("/state", get(api::get_state))
        .route("/settings", put(api::put_settings))
        .route("/providers/templates", get(api::provider_templates))
        .route("/providers", get(api::list_providers).post(api::add_provider))
        .route("/providers/order", put(api::provider_order))
        .route("/providers/{id}", put(api::update_provider).delete(api::delete_provider))
        .route("/providers/{id}/credentials", get(crate::credentials_api::list_credentials).post(crate::credentials_api::add_credential))
        .route("/providers/{id}/credentials/{name}", delete(crate::credentials_api::remove_credential))
        .route("/providers/{id}/fetch-models", post(api::fetch_models))
        .route("/providers/{id}/test", post(api::test_provider))
        .route("/models", get(api::list_models))
        .route("/tools", get(api::list_tools))
        .route("/ui/tools/{name}/call", post(api::call_tool_ui))
        .route("/sessions", get(api::list_sessions).post(api::create_session))
        .route("/sessions/{id}", get(api::get_session).delete(api::delete_session))
        .route("/sessions/{id}/messages", post(api::post_message))
        .route("/sessions/{id}/images", post(api::post_image).layer(axum::extract::DefaultBodyLimit::max(api::UPLOAD_BODY_BYTES)))
        .route("/sessions/{id}/images/{image_id}", get(api::get_image))
        .route("/sessions/{id}/artifacts", post(api::post_artifact).layer(axum::extract::DefaultBodyLimit::max(api::ARTIFACT_BODY_BYTES)))
        .route("/sessions/{id}/artifacts/{artifact_id}", get(api::get_artifact))
        .route("/sessions/{id}/artifacts/{artifact_id}/meta", get(api::get_artifact_meta))
        .route("/sessions/{id}/artifacts/{artifact_id}/telegram", post(api::post_artifact_telegram))
        .route("/sessions/{id}/cancel", post(api::cancel_session))
        .route("/sessions/{id}/retry", post(api::retry_session))
        .route("/sessions/{id}/compact", post(crate::compact_api::compact_session))
        .route("/sessions/{id}/todo", put(crate::todo_api::put_todo))
        .route("/sessions/{id}/task", get(crate::task_api::get_task))
        .route("/sessions/{id}/context", get(crate::context_api::get_context))
        .route("/sessions/{id}/recording", get(crate::recording_api::get_recording).put(crate::recording_api::put_recording))
        .route("/sessions/{id}/background", get(crate::background_api::get_list))
        .route("/background/{task_id}/output", get(crate::background_api::get_output))
        .route("/background/{task_id}/stop", post(crate::background_api::post_stop))
        .route("/sessions/{id}/plan", post(crate::plan_api::post_plan))
        .route("/sessions/{id}/model", put(crate::model_api::put_model))
        .route("/sessions/{id}/project", put(crate::project_api::put_project))
        .route("/sessions/{id}/pin", put(crate::project_api::put_pin))
        .route("/sessions/{id}/title", put(crate::project_api::put_title))
        .route("/sessions/{id}/archive", put(crate::project_api::put_archive))
        .route("/sessions/{id}/fork", post(crate::fork_api::post_fork))
        .route("/sessions/{id}/images-notice", put(crate::project_api::put_images_notice))
        .route("/projects", get(crate::project_api::get_projects).post(crate::projects::http::post_project))
        .route("/projects/{name}", delete(crate::projects::http::delete_project).patch(crate::projects::http::patch_project))
        .route("/project-rules/view", get(crate::project_rules::http::view))
        .route("/approvals/{id}", post(api::resolve_approval))
        .route("/stop-all", post(api::stop_all))
        .route("/package/stop", post(crate::root_api::post_package_stop))
        .route("/root", get(crate::root_api::get_root))
        // The owner's capture card (network-guard.md section 24.6): the helper captures, never the daemon.
        .route("/netguard/capture", get(crate::net::guard::capture_http::get).post(crate::net::guard::capture_http::post))
        .route("/system", get(api::get_system))
        .route("/doctor", get(api::get_doctor))
        .route("/audit", get(api::get_audit))
        .route("/audit/verify", get(api::verify_audit))
        .route("/alerts", get(crate::watch::http::list))
        .route("/alerts/{id}/ack", post(crate::watch::http::ack))
        .route("/alerts/{id}/investigate", post(crate::watch::http::investigate))
        .route("/net", get(crate::net::tools::http::status))
        .route("/net/router", put(crate::net::tools::http::configure))
        .route("/net/devices", get(crate::net::tools::http::devices))
        .route("/net/top", get(crate::net::tools::http::top))
        .route("/net/unblock", post(crate::net::tools::http::unblock))
        .route("/disk", get(crate::disk_api::get))
        .route("/disk/scan", get(crate::disk_api::get_scan).post(crate::disk_api::post_scan).delete(crate::disk_api::delete_scan))
        .route("/disk/open", post(crate::disk_api::post_open))
        .route("/disk/model-dupes", get(crate::disk_dupes_api::get).post(crate::disk_dupes_api::post).delete(crate::disk_dupes_api::delete))
        .route("/disk/cleanup", get(crate::disk_cleanup_api::get_all))
        .route("/disk/cleanup/{group}", get(crate::disk_cleanup_api::get_one))
        .route("/disk/cleanup/{group}/list", post(crate::disk_cleanup_api::post_list).delete(crate::disk_cleanup_api::delete_list))
        .route("/disk/cleanup/{group}/remove", post(crate::disk_cleanup_api::post_remove))
        .route("/footprint", get(crate::footprint_api::get))
        .route("/footprint/unit", get(crate::footprint_api::get_unit).post(crate::footprint_api::post_unit))
        .route("/footprint/growth", get(crate::footprint_growth::get))
        .route("/footprint/sweep", post(crate::footprint_growth::post_sweep))
        .route("/health", get(crate::health_api::get_last))
        .route("/health/scan", post(crate::health_api::post_scan))
        .route("/health/weekly", get(crate::health_weekly::http::get).put(crate::health_weekly::http::put))
        .route("/health/weekly/run", post(crate::health_weekly::http::run))
        .route("/health/open", post(crate::health_weekly::http::open))
        .route("/sentinel", get(crate::sentinel::http::status))
        .route("/sentinel/honeytokens", post(crate::sentinel::http::honeytokens))
        .route("/sentinel/rebaseline", post(crate::sentinel::http::rebaseline))
        .route("/changes", get(api::list_changes))
        .route("/changes/{id}/undo", post(api::undo_change))
        .route("/changes/{id}/diff", get(crate::diff::http::change_diff))
        .route("/changes/{id}/comments", post(crate::diff::comments::post_change))
        .route("/diff", post(crate::diff::http::post))
        .route("/tasks", get(crate::tasks::http::list).post(crate::tasks::http::add))
        .route("/tasks/{id}", put(crate::tasks::http::update).delete(crate::tasks::http::delete))
        .route("/tasks/{id}/run", post(crate::tasks::http::run))
        .route("/tasks/{id}/runs", get(crate::tasks::http::runs))
        .route("/tasks/{id}/cancel", post(crate::tasks::http::cancel))
        .route("/tasks/templates", get(crate::tasks::http::templates))
        .route("/tasks/templates/{id}", post(crate::tasks::http::add_template))
        .route("/tasks/preview", get(crate::tasks::http::preview))
        .route("/media/budget", get(crate::media::budget::get_budget))
        // Media jobs (media.md section 9.2, api.md section 19.1): the owner's list, one job, Cancel and Retry.
        .route("/media/jobs", get(crate::media::jobs_api::get_jobs))
        .route("/media/jobs/{id}", get(crate::media::jobs_api::get_job))
        .route("/media/jobs/{id}/cancel", post(crate::media::jobs_api::post_cancel))
        .route("/media/jobs/{id}/retry", post(crate::media::jobs_api::post_retry))
        .route("/media/recipes", get(crate::media::recipes_api::list_recipes).post(crate::media::recipes_api::create_recipe))
        .route("/media/recipes/{name}", put(crate::media::recipes_api::update_recipe).delete(crate::media::recipes_api::delete_recipe))
        .route("/media/recipes/{name}/render", post(crate::media::recipes_api::render_recipe))
        .route("/skills", get(crate::skills_api::list).post(crate::skills_api::create_skill))
        .route("/skills/rescan", post(crate::skills_api::rescan))
        .route("/skills/{name}", get(crate::skills_api::get_one).put(crate::skills_api::update_skill).delete(crate::skills_api::delete_skill))
        .route("/skills/{name}/enabled", put(crate::skills_api::set_enabled))
        .route("/skills/{name}/project", delete(crate::skills_api::clear_project))
        .route("/skills/import-sources", get(crate::skills_sources_api::import_sources))
        .route("/skills/import", post(crate::skills_sources_api::import))
        .route("/skills/sources", get(crate::skills_sources_api::list_sources).post(crate::skills_sources_api::add_source))
        .route("/skills/sources/{id}", delete(crate::skills_sources_api::remove_source))
        .route("/skills/sources/{id}/sync", post(crate::skills_sources_api::sync_source))
        .route("/memory", get(crate::memory::http::list).post(crate::memory::http::create))
        .route("/memory/search", get(crate::memory::http::search))
        .route("/memory/embedding", get(crate::memory::http::embedding))
        .route("/memory/{name}", put(crate::memory::http::update).delete(crate::memory::http::delete))
        .route("/memory/{name}/forget", post(crate::memory::http::forget))
        .route("/ui/report", post(crate::ui::http::report))
        .route("/ui/window", post(crate::ui::http::window))
        .route("/ui/window-host", get(crate::appwin::host_switch::http::status))
        .route("/ui/window-host/apply", post(crate::appwin::host_switch::http::apply))
        .route("/ui/frame", post(crate::ui::http::frame))
        .route("/ui/ready", post(crate::ui::http::ready))
        .route("/ui/ticket", post(crate::appwin::ticket::issue_route))
        .route("/ui/snapshot/{id}", post(crate::ui::http::snapshot))
        .route("/voice/levels", get(crate::voice_levels::http::levels))
        .route("/voice/demo", post(crate::voice_levels::http::demo))
        .route("/voice/start", post(crate::audio::http::start))
        .route("/voice/stop", post(crate::audio::http::stop))
        .route("/voice/mute", post(crate::audio::http::mute))
        .route("/voice/state", get(crate::audio::http::state))
        .route("/voice/devices", get(crate::audio::http::devices))
        .route("/voice/listen-start", post(crate::listen_start::route))
        .route("/voice/listen-marker", post(crate::listen_start::marker_route))
        .route("/voice/providers", get(crate::speech::http::list))
        .route("/voice/providers/{id}/key", put(crate::speech::http::put_key).delete(crate::speech::http::delete_key))
        .route("/voice/test/stt", post(crate::speech::http::test_stt))
        .route("/voice/test/tts", post(crate::speech::http::test_tts))
        .route("/voice/local", get(crate::speech::local::http::view))
        .route("/voice/local/{engine}/install", post(crate::speech::local::http::install))
        .route("/voice/local/{engine}/{choice}", delete(crate::speech::local::http::remove))
        .route("/browser/status", get(crate::browser::http::status))
        .route("/browser/attach/connect", post(crate::browser::http::connect))
        .route("/browser/attach/disconnect", post(crate::browser::http::disconnect))
        .route("/telegram", get(crate::bots::http::get).put(crate::bots::http::put))
        .route("/telegram/token", post(crate::bots::http::set_token).delete(crate::bots::http::delete_token))
        .route("/telegram/pairing-code", post(crate::bots::http::pairing_code))
        .route("/telegram/pairing", delete(crate::bots::http::unpair))
        .route("/telegram/test", post(crate::bots::http::test_message))
        .route("/usage", get(crate::usage::http::get))
        .route("/whats-new", get(crate::whats_new::http::get))
        .route("/usage/report", get(crate::usage::http::report))
        .route("/usage/spend", get(crate::spend::http::get))
        .route("/usage/refresh", post(crate::usage::http::refresh))
        .route("/routes", get(crate::routes::http::get))
        .route("/routes/log", get(crate::routes::http::log))
        .route("/workflows", get(crate::runs::http::workflows).post(crate::runs::http::workflow_post))
        .route("/workflows/{name}", get(crate::runs::http::workflow_get).put(crate::runs::http::workflow_put).delete(crate::runs::http::workflow_delete))
        .route("/workflows/{name}/duplicate", post(crate::runs::http::workflow_duplicate))
        .route("/workflows/{name}/schedule", get(crate::runs::schedule::get).put(crate::runs::schedule::put).delete(crate::runs::schedule::delete))
        .route("/runs", get(crate::runs::http::list).post(crate::runs::http::post))
        .route("/runs/{id}", get(crate::runs::http::get))
        .route("/runs/{id}/rerun", post(crate::runs::pins::post_rerun))
        .route("/runs/{id}/pins", get(crate::runs::pins::get_pins))
        .route("/runs/{id}/stop", post(crate::runs::http::stop))
        .route("/runs/{id}/pause", post(crate::runs::http::pause))
        .route("/runs/{id}/continue", post(crate::runs::http::resume))
        .route("/runs/{id}/plan", post(crate::runs::http::post_plan))
        .route("/runs/{id}/tasks/{task}/decision", post(crate::runs::http::post_decision))
        .route("/runs/{id}/tasks/{task}/comments", post(crate::runs::comments::post))
        .route("/runs/{id}/worktrees/cleanup", post(crate::runs::http::worktrees_cleanup))
        .route("/runs/{id}/tasks/{task}/continue", post(crate::runs::http::task_continue))
        .route("/runs/{id}/tasks/{task}/retry", post(crate::runs::http::task_retry))
        .route("/runs/{id}/tasks/{task}/assign", post(crate::runs::http::task_assign))
        .route("/runs/{id}/tasks/{task}/findings/{finding}/reopen", post(crate::runs::http::finding_reopen))
        .route("/runs/{id}/tasks/{task}/budget", post(crate::runs::budget::post_raise))
        .route("/runs/{id}/tasks/{task}/model", post(crate::runs::budget::post_model))
        .route("/runs/{id}/tasks/{task}/diff", get(crate::runs::http::task_diff))
        .route("/runs/{id}/questions/{qid}/answer", post(crate::runs::http::post_answer))
        .route("/runs/{id}/checks/approve", post(crate::runs::checks::approve))
        .route("/runs/{id}/pushes/{task}", post(crate::runs::push::post))
        .route("/runs/{id}/pulls/{task}", post(crate::runs::push::post_pull))
        .route("/runs/{id}/pulls/{task}/watch", post(crate::readiness::http::post_watch).delete(crate::readiness::http::delete_watch))
        .route("/runs/{id}/pulls/{task}/watch/check", post(crate::readiness::http::post_check))
        .route("/readiness", get(crate::readiness::http::get))
        .route("/runs/{id}/pushes/{task}/reopen", post(crate::runs::push::post_reopen))
        .route("/compare", get(crate::runs::compare::get_list).post(crate::runs::compare::post))
        .route("/compare/estimate", post(crate::runs::compare::post_estimate))
        .route("/compare/{id}", get(crate::runs::compare::get_one).delete(crate::runs::compare::delete))
        .route("/compare/{id}/stop", post(crate::runs::compare::stop))
        .route("/compare/{id}/continue", post(crate::runs::compare::resume))
        .route("/compare/{id}/checks/approve", post(crate::runs::compare::approve))
        .route("/compare/{id}/keep", post(crate::runs::compare::keep))
        .route("/compare/{id}/cleanup", post(crate::runs::compare::cleanup))
        .route("/scorecard", get(crate::runs::scorecard::get_route))
        .route("/scorecard/reset", post(crate::runs::scorecard::post_reset))
        .route("/checks/approvals", get(crate::runs::checks::list))
        .route("/checks/approvals/{id}", delete(crate::runs::checks::revoke))
        .route("/checks/sandbox", get(crate::runs::checks::get_sandbox).put(crate::runs::checks::put_sandbox))
        .route("/tickets", get(crate::tickets::http::get).post(crate::tickets::http::post))
        .route("/tickets/check", post(crate::tickets::http::post_check))
        .route("/tickets/signals", get(crate::tickets::signals::http::get))
        .route("/tickets/signals/set-aside", post(crate::tickets::signals::http::post_set_aside))
        .route("/tickets/proposals", post(crate::tickets::signals::http::post))
        .route("/tickets/{key}", put(crate::tickets::http::put).delete(crate::tickets::http::delete))
        .route("/tickets/{key}/related", get(crate::tickets::http::related))
        .route("/tickets/{key}/comments", post(crate::diff::comments::post_ticket))
        .route("/tickets/{key}/align", post(crate::tickets::http::align))
        .route("/tickets/{key}/jira", get(crate::tickets::jira::http::get))
        .route("/tickets/{key}/jira/remote", get(crate::tickets::jira::http::remote))
        .route("/tickets/{key}/jira/create", post(crate::tickets::jira::http::create))
        .route("/tickets/{key}/jira/update", post(crate::tickets::jira::http::update))
        .route("/tickets/{key}/desk", get(crate::tickets::desk::http::get))
        .route("/tickets/{key}/desk/plan", post(crate::tickets::desk::http::post_plan))
        .route("/tickets/{key}/desk/go", post(crate::tickets::desk::http::post_go))
        .route("/tickets/{key}/desk/changes", post(crate::tickets::desk::http::post_changes))
        .route("/tickets/{key}/desk/drop", post(crate::tickets::desk::http::post_drop))
        .route("/tickets/{key}/desk/build", post(crate::tickets::desk::http::post_build))
        .route("/self-queue", get(crate::self_queue::http::get))
        .route("/review", get(crate::review::http::get))
        .route("/review/start", post(crate::review::http::post_start))
        .route("/review/findings/{id}/accept", post(crate::review::http::post_accept))
        .route("/review/findings/{id}/drop", post(crate::review::http::post_drop))
        .route("/review/findings/{id}/join", post(crate::review::http::post_join))
        .route("/training", get(crate::training::http::get))
        .route("/training/teacher", get(crate::training::http::teacher))
        .route("/training/estimate", post(crate::training::http::estimate))
        .route("/training/code/preview", post(crate::training::http::code_preview))
        .route("/training/datasets", get(crate::training::http::datasets).post(crate::training::http::dataset_add))
        .route("/training/datasets/{id}", delete(crate::training::http::dataset_remove))
        .route("/training/hub/preview", post(crate::training::hub::http::preview))
        .route("/training/hub/preview/rows", post(crate::training::hub::http::preview_rows))
        .route("/training/hub/datasets", get(crate::training::hub::http::list).post(crate::training::hub::http::download))
        .route("/training/hub/datasets/{key}", delete(crate::training::hub::http::remove))
        .route("/training/hub/datasets/{key}/cancel", post(crate::training::hub::http::cancel))
        .route("/training/hub/datasets/{key}/prepare", post(crate::training::hub::http::prepare))
        .route("/training/env/setup", post(crate::training::http::env_setup).delete(crate::training::http::env_cancel))
        .route("/training/runs", post(crate::training::http::start))
        .route("/training/runs/{id}", get(crate::training::http::run).delete(crate::training::http::remove))
        .route("/training/runs/{id}/use", post(crate::training::http::use_model))
        .route("/training/runs/{id}/pause", post(crate::training::http::pause))
        .route("/training/runs/{id}/resume", post(crate::training::http::resume))
        .route("/training/runs/{id}/cancel", post(crate::training::http::cancel))
        .route("/local-models", get(crate::local_models::http::get))
        .route("/local-models/hub/search", get(crate::local_models::hub_http::search))
        .route("/local-models/hub/repo", get(crate::local_models::hub_http::repo))
        .route("/local-models/hub/token", get(crate::local_models::hub_http::token_state).put(crate::local_models::hub_http::token_set).delete(crate::local_models::hub_http::token_clear))
        .route("/local-models/picks", get(crate::local_models::picks_http::list).post(crate::local_models::picks_http::add).put(crate::local_models::picks_http::note).delete(crate::local_models::picks_http::remove))
        .route("/local-models/picks/seed", post(crate::local_models::picks_http::seed))
        .route("/local-models/folder", get(crate::local_models::folder_http::state).post(crate::local_models::folder_http::change))
        .route("/local-models/folder/repin", post(crate::local_models::folder_http::repin))
        .route("/local-models/folder/move", get(crate::local_models::move_root::http::plan).post(crate::local_models::move_root::http::start))
        .route("/local-models/folder/move/status", get(crate::local_models::move_root::http::status))
        .route("/local-models/folder/move/cancel", post(crate::local_models::move_root::http::cancel))
        .route("/local-models/library", get(crate::local_models::library_http::list))
        .route("/local-models/library/add", post(crate::local_models::library_http::add).delete(crate::local_models::library_http::forget))
        .route("/local-models/library/ollama", post(crate::local_models::runtime_http::register).delete(crate::local_models::runtime_http::unregister))
        .route("/local-models/router", get(crate::local_models::runtime_http::router))
        .route("/local-models/router/load", post(crate::local_models::runtime_http::load))
        .route("/local-models/router/unload", post(crate::local_models::runtime_http::unload))
        .route("/local-models/library/measure", post(crate::local_models::runtime_http::measure))
        .route("/local-models/library/file", delete(crate::local_models::library_http::delete_file))
        .route("/local-models/catalog", delete(crate::local_models::library_http::remove_catalog))
        .route("/local-models/downloads", get(crate::local_models::download_http::list).post(crate::local_models::download_http::start))
        .route("/local-models/downloads/{id}", delete(crate::local_models::download_http::cancel))
        .route("/local-models/downloads/{id}/pause", post(crate::local_models::download_http::pause))
        .route("/local-models/downloads/{id}/resume", post(crate::local_models::download_http::resume))
        .route("/local-models/pull", post(crate::local_models::http::pull))
        .route("/local-models/pull/{id}", delete(crate::local_models::http::cancel))
        .route("/local-models/migrate", get(crate::local_models::migrate::http::preview).post(crate::local_models::migrate::http::apply))
        .route("/local-models/migrate/runs", get(crate::local_models::migrate::http::runs))
        .route("/local-models/migrate/{id}", get(crate::local_models::migrate::http::one))
        .route("/local-models/migrate/{id}/cancel", post(crate::local_models::migrate::http::cancel))
        .route("/local-models/migrate/{id}/continue", post(crate::local_models::migrate::http::resume))
        .route("/local-models/migrate/{id}/undo", post(crate::local_models::migrate::http::undo))
        .route("/local-models/migrate/{id}/backup", delete(crate::local_models::migrate::http::delete_backup))
        .route("/local-models/runtime", get(crate::local_models::runtime::http::runtime).delete(crate::local_models::runtime::http::remove))
        .route("/local-models/runtime/setup", get(crate::local_models::runtime::http::dry_run).post(crate::local_models::runtime::http::apply))
        .route("/local-models/runtime/rollback", post(crate::local_models::runtime::http::rollback))
        .route("/local-models/{id}", delete(crate::local_models::http::remove))
        .route("/ocr", get(crate::ocr::http::get))
        .route("/ocr/licence", get(crate::ocr::http::licence))
        .route("/ocr/install", post(crate::ocr::http::install))
        .route("/ocr/read", post(crate::ocr::http::read).layer(axum::extract::DefaultBodyLimit::max(crate::ocr::http::UPLOAD_BODY_BYTES)))
        .route("/ocr/{what}", delete(crate::ocr::http::remove))
        .route("/document-password/{id}", post(crate::ocr::http::password))
        .route("/screen-watch", get(crate::screen_watch::http::get).delete(crate::screen_watch::http::delete))
        .route("/screen-watch/model", get(crate::screen_watch::http::model))
        .route("/tracker", get(crate::tracker::http::get))
        .route("/tracker/pause", post(crate::tracker::http::pause))
        .route("/tracker/resume", post(crate::tracker::http::resume))
        .route("/tracker/today", get(crate::tracker::http::today))
        .route("/tracker/current", put(crate::tracker::http::put_current))
        .route("/tracker/reminder", post(crate::tracker::http::reminder))
        .route("/tracker/answer", post(crate::tracker::http::answer))
        .route("/tracker/ticket/{key}", get(crate::tracker::http::ticket))
        .route("/tracker/record-now", post(crate::tracker::http::record_now))
        .route("/tracker/forget", post(crate::tracker::http::forget))
        .route("/tracker/activities", delete(crate::tracker::http::delete_all))
        .route("/tracker/activities/{id}", delete(crate::tracker::http::delete_one))
        .route("/time/evidence", get(crate::tracker::evidence::http::get).delete(crate::tracker::evidence::http::delete))
        .route("/time/evidence/collect", post(crate::tracker::evidence::http::collect))
        .route("/time/day", get(crate::tracker::worklog::http::get_day).put(crate::tracker::worklog::http::put_day))
        // The one route that writes to Jira: the owner's click on the Time view (time-tracker.md section 13).
        .route("/time/day/{date}/log", post(crate::tracker::worklog::log_http::post))
        // The page's confirmation of the review is open: the desktop tools refuse a click they cannot place (section 13.7.1).
        .route("/time/review/confirm", post(crate::tracker::worklog::review_http::confirm))
        .route("/time/month", get(crate::tracker::worklog::http::get_month))
        .route("/time/jira", get(crate::tracker::worklog::http::get_jira))
        .route("/time/jira/credential", put(crate::tracker::worklog::http::put_credential).delete(crate::tracker::worklog::http::delete_credential))
        .route("/time/jira/test", post(crate::tracker::worklog::http::test))
        .route("/time/jira/issue", get(crate::tracker::worklog::http::issue))
        .route("/time/jira/search", get(crate::tracker::worklog::http::search))
        .route("/time/jira/worklogs", get(crate::tracker::worklog::http::worklogs))
        .route("/home-assistant", get(crate::home::http::get))
        .route("/home-assistant/token", put(crate::home::http::put_token).delete(crate::home::http::delete_token))
        .route("/home-assistant/test", post(crate::home::http::test))
        .route("/markets", get(crate::markets::http::get))
        .route("/markets/watchlist", get(crate::markets::http::get_watchlist).put(crate::markets::http::put_watchlist))
        .route("/markets/events", get(crate::markets::http::get_events))
        .route("/markets/events/{id}/mute", post(crate::markets::http::mute))
        .route("/markets/feeds/test", post(crate::markets::http::test_feed))
        .route("/markets/stocks-key", put(crate::markets::http::put_key).delete(crate::markets::http::delete_key))
        .route("/markets/refresh", post(crate::markets::http::refresh))
        .route("/markets/holdings", get(crate::markets::holdings_http::get).post(crate::markets::holdings_http::post))
        .route("/markets/holdings/lots/{id}", put(crate::markets::holdings_http::put_lot).delete(crate::markets::holdings_http::delete_lot))
        .route("/markets/holdings/{ticker}", delete(crate::markets::holdings_http::delete_position))
        .route("/markets/holdings/{ticker}/stop", put(crate::markets::holdings_http::put_stop))
        .route("/markets/rules", get(crate::markets::rules_http::get).post(crate::markets::rules_http::post))
        .route("/markets/rules/backtest", post(crate::markets::rules_http::backtest))
        .route("/markets/rules/{id}", put(crate::markets::rules_http::put).delete(crate::markets::rules_http::delete))
        .route("/markets/rules/{id}/enabled", put(crate::markets::rules_http::put_enabled))
        .route("/calendar", get(crate::calendar::http::get))
        .route("/calendar/client", put(crate::calendar::http::put_client))
        .route("/calendar/connect", post(crate::calendar::http::connect))
        .route("/calendar/disconnect", post(crate::calendar::http::disconnect))
        .route("/calendar/maps-key", put(crate::calendar::http::put_maps_key))
        .route("/calendar/maps-test", post(crate::calendar::http::maps_test))
        .route("/calendar/report", post(crate::calendar::http::report))
        .route("/web/reader", get(crate::web::reader::http::get))
        .route("/web/reader/open", post(crate::web::reader::http::open))
        .route("/web/reader/sites/{host}", delete(crate::web::reader::http::forget))
        .route("/web/reader/profile", delete(crate::web::reader::http::clear))
        .route("/web/brave-key", get(crate::web::http::get_key).put(crate::web::http::put_key).delete(crate::web::http::delete_key))
        .route("/import/scan", get(crate::import::http::get_scan))
        .route("/import/jobs", post(crate::import::http::start))
        .route("/import/jobs/{id}", get(crate::import::http::get_job))
        .route("/import/commands", get(crate::import::commands_http::get).post(crate::import::commands_http::post))
        .route("/import/instructions", get(crate::import::instructions_http::get).post(crate::import::instructions_http::post))
        .route("/import/mcp", get(crate::import::mcp_http::get).post(crate::import::mcp_http::post))
        .route("/mcp", get(crate::mcp_client::http::get))
        .route("/code-graph", get(crate::code_graph::route::get))
        .route("/mcp/servers", post(crate::mcp_client::http::add))
        .route("/mcp/servers/{name}", put(crate::mcp_client::http::put_server).delete(crate::mcp_client::http::delete))
        .route("/mcp/servers/{name}/restart", post(crate::mcp_client::http::restart))
        .route("/mcp/servers/{name}/tools/{tool}", put(crate::mcp_client::http::put_tool))
        .route("/mcp/servers/{name}/tools", post(crate::mcp_client::http_remote::bulk))
        .route("/mcp/test", post(crate::mcp_client::http_remote::test))
        .route("/mcp/paste", post(crate::mcp_client::http_remote::paste))
        .route("/mcp/servers/{name}/oauth/start", post(crate::mcp_client::oauth::http::start))
        .route("/mcp/servers/{name}/oauth/client", post(crate::mcp_client::oauth::http::client))
        .route("/mcp/servers/{name}/oauth/wait", post(crate::mcp_client::oauth::http::wait))
        .route("/mcp/servers/{name}/oauth/cancel", post(crate::mcp_client::oauth::http::cancel))
        .route("/mcp/servers/{name}/oauth/logout", post(crate::mcp_client::oauth::http::logout))
        .route("/coders", get(crate::coders::http::list))
        .route("/coders/test", post(crate::coders::http::test))
        .route("/coders/sessions", get(crate::coders::history::sessions))
        .route("/coders/terminal", post(crate::coders::terminal::open))
        .route("/coders/{id}/review", get(crate::coders::review::route))
        .route("/coders/{name}", put(crate::coders::owner_http::put).delete(crate::coders::owner_http::delete))
        .route("/agents", get(crate::subagents::http::list))
        .route("/agents/{id}/message", post(crate::subagents::tell_http::post))
        .route("/agents/{name}", put(crate::subagents::http::put_profile).delete(crate::subagents::http::delete))
        .route("/sessions/{id}/subagents/{child}/stop", post(crate::subagents::http::stop))
        .route("/sessions/{id}/subagents", get(crate::subagents::steer_http::list))
        .route("/sessions/{id}/subagents/{child}", get(crate::subagents::steer_http::get))
        .route("/hooks", get(crate::hooks::http::list).post(crate::hooks::http::create))
        .route("/hooks/{id}", put(crate::hooks::http::update).delete(crate::hooks::http::delete))
        .route("/hooks/{id}/test", post(crate::hooks::http::test))
        .route("/widgets/{session}/{id}", get(crate::widgets::get_widget))
        .route("/extension", get(crate::capture::http::get))
        .route("/extension/pairing-code", post(crate::capture::http::pairing_code))
        .route("/extension/keys/{id}", delete(crate::capture::http::delete_key))
        // The ticket that opens `/ws` or `/live` (token-guard.md section 4.2): the token is in no address.
        .route("/socket-ticket", post(crate::socket_ticket::issue_route))
        .route("/agent-tokens", get(crate::agent_api::owner::get).post(crate::agent_api::owner::post))
        .route("/agent-tokens/{id}", put(crate::agent_api::owner::put).delete(crate::agent_api::owner::delete))
        .route("/agent-tokens/{id}/unlock", post(crate::agent_api::owner::unlock))
        // The allow list of commands (allow-list.md section 6): the owner's routes, with the store as their state.
        .merge(crate::allow_list::http::routes(state.allow_list.clone()))
        .merge(crate::net::guard::http::routes(state.net.clone()))
        .merge(crate::net::guard::http_owner::routes(state.net.clone()))
        // A path under /api that matches no route is a 404 of the API, never the page (shell.md section 7).
        .fallback(api_not_found);
    let api_routes = guard_api(api_routes, Arc::new(state.token.clone()));

    // The one calendar route without the bearer token: Google sends the owner's browser here
    // (calendar.md section 1). It takes a known `state` and a loopback peer only.
    // The capture routes of the browser extension (extension.md section 4): their own door (a capture key and its origin), mounted
    // beside the nested API so that a capture key is never offered to a route of it.
    let app = Router::new()
        .route("/api/calendar/oauth/callback", get(crate::calendar::http::callback))
        .merge(crate::capture::routes::routes(state.capture.clone()))
        // The window's one-time ticket is exchanged for the token here (shell.md section 10.4): no bearer, loopback only.
        .merge(crate::appwin::ticket::routes(crate::appwin::ticket::Door { tickets: state.windows.tickets().clone(), token: Arc::new(state.token.clone()), port: crate::paths::port() }))
        // The routes of an outside agent (agent-integration.md section 3): their own door, an agent token only.
        .merge(crate::agent_api::routes::routes(state.agent_api.clone()))
        .nest("/api", api_routes)
        .route("/ws", any(ws::ws_handler))
        .route("/live", any(crate::live::ws_live));

    // Static web UI when web/dist exists (SPA fallback to index.html, no auth: the app
    // gets the token for a one-time window ticket). Added before the layers below so the Host
    // check covers static files too (DNS rebinding).
    let dist = crate::paths::Paths::resolve().web_dist();
    let app = if dist.is_dir() { with_web(app, &dist) } else { app };
    app.layer(middleware::from_fn(host_check))
        .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024))
        .with_state(state)
}

pub async fn serve(state: Arc<AppState>) -> anyhow::Result<()> {
    let app = router(state.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", crate::paths::port())).await?;
    // Only the daemon that owns the port may close the run another daemon stopped in (local-models.md section 13D.4).
    state.local_models.recover_migrations();
    state.local_models.recover_moves();
    state.local_models.recover_setup();
    {
        let s = state.settings.read().unwrap();
        crate::startup::greet(&s.startup.greeting, &s.persona);
    }
    let port = crate::paths::port();
    println!("kagentd {} listening on http://127.0.0.1:{port}", state.version);
    // The token is printed nowhere (token-guard.md section 4.1): a window opens with a one-time ticket.
    println!("{}", start_line());
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(shutdown_signal()).await?;
    Ok(())
}

/// What the start line says instead of an address with the token (token-guard.md section 4.1).
pub fn start_line() -> &'static str {
    "open KAgent from the tray, or run scripts/kagent-open.sh (the window opens with a one-time ticket)"
}

/// Ctrl+C or SIGTERM (systemd stop): finish in-flight requests, then return.
async fn shutdown_signal() {
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = term => {},
    }
    tracing::info!("shutdown requested");
}

#[cfg(test)]
mod cache_tests {
    use super::page_cache_control;

    #[test]
    fn the_page_is_checked_on_every_load_and_hashed_files_are_kept() {
        assert_eq!(page_cache_control("/"), Some("no-cache"));
        assert_eq!(page_cache_control("/index.html"), Some("no-cache"));
        assert_eq!(page_cache_control("/settings/models"), Some("no-cache"));
        assert_eq!(page_cache_control("/assets/index-D9ITp-Ul.js"), Some("public, max-age=31536000, immutable"));
        for api in ["/api/state", "/ws", "/live"] {
            assert_eq!(page_cache_control(api), None, "{api}");
        }
    }
}

#[cfg(test)]
mod web_tests {
    use super::*;

    /// A listener with a stand-in API of the same shape as `router` (a nested router with the fallback) and the page.
    async fn serve(dist: &std::path::Path) -> String {
        let api = Router::new().route("/state", get(|| async { "state" })).fallback(api_not_found);
        let app = with_web(Router::new().nest("/api", api), dist);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn an_address_of_the_window_gets_the_page_and_an_unknown_api_route_a_404_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<!doctype html><title>KAgent</title>").unwrap();
        let url = serve(dir.path()).await;
        for path in ["/", "/settings/models", "/tickets/KA-1", "/chat/0a1b2c", "/runs/run_1/T2"] {
            let res = reqwest::get(format!("{url}{path}")).await.unwrap();
            assert_eq!(res.status(), 200, "{path}");
            assert_eq!(res.headers()["cache-control"], "no-cache", "{path}");
            assert_eq!(res.headers()["content-security-policy"], "frame-ancestors 'none'", "{path}: no other page frames KAgent's");
            assert!(res.text().await.unwrap().contains("<title>KAgent</title>"), "{path}");
        }
        let ok = reqwest::get(format!("{url}/api/state")).await.unwrap();
        assert_eq!(ok.text().await.unwrap(), "state");
        for path in ["/api/nothing", "/api/sessions/s1/nothing"] {
            let res = reqwest::get(format!("{url}{path}")).await.unwrap();
            assert_eq!(res.status(), 404, "{path}");
            assert_eq!(res.headers()["content-type"], "application/json", "{path}");
            let body: serde_json::Value = res.json().await.unwrap();
            assert_eq!(body["error"]["code"], "not_found", "{path}");
        }
    }
}

#[cfg(test)]
#[path = "route_walk_tests.rs"]
mod route_walk;
