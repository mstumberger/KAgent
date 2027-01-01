//! The class of a route for a phone (remote.md section 6.4): looked up from the route the router matched and the method, never from the
//! text of the address. What is in no table is refused.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

/// The table of the routes that pass or need a Step-up.
static ROUTES: &str = include_str!("routes.txt");

/// `(path under /api, methods that pass, methods that need a Step-up)` of every line; a line of another shape decides nothing, so its
/// route is refused.
pub(super) fn rows() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    ROUTES.lines().filter(|l| l.starts_with('/')).filter_map(|l| {
        let mut parts = l.split('|').map(str::trim);
        let row = (parts.next()?, parts.next()?, parts.next()?);
        parts.next().is_none().then_some(row)
    })
}

/// What the daemon does with a remote request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Pass,
    /// Runs only with a Step-up (section 9).
    StepUp,
    /// Done at the machine only; the words say what it is.
    Refused(&'static str),
    /// What the body asks decides (`BY_BODY`, `of_body`).
    Body,
    /// The handler decides, on what it finds there, and answers `step_up_required` itself (`BY_HANDLER`).
    Handler,
}

/// `(path under /api, method)` of the routes whose class is read from the body.
pub(super) const BY_BODY: &[(&str, &str)] = &[("/settings", "PUT"), ("/skills/{name}/enabled", "PUT"), ("/projects/{name}", "PATCH"), ("/runs/{id}/plan", "POST")];

/// `(path under /api, method)` of the routes whose handler asks for the Step-up (`audit::remote::unsigned`): the text of the request does not
/// say whether a folder is one of the owner's projects, whether a memory waits for his review, or whether an alert is one that always asks.
pub(super) const BY_HANDLER: &[(&str, &str)] = &[("/sessions", "POST"), ("/sessions/{id}/project", "PUT"), ("/runs", "POST"), ("/compare", "POST"), ("/memory/{name}", "PUT"), ("/alerts/{id}/ack", "POST")];

const REMOTE_ITSELF: &str = "remote access is changed in Settings -> Remote access";
/// security-checks.md section 11: every route of it, and its settings, are the machine's.
const SECCHECK: &str = "security checks are used at the machine only";
/// Why a route that is in no table is refused.
const UNDECIDED: &str = "this route is not open to a phone";

/// `(path under /api, methods, what it is)`.
pub(super) const REFUSED: &[(&str, &str, &str)] = &[
    ("/ui/report", "POST", "the window's own answers"),
    ("/ui/window", "POST", "the window's own answers"),
    ("/ui/window-host", "GET", "the window's own answers"),
    ("/ui/window-host/apply", "POST", "the window's own answers"),
    ("/ui/frame", "POST", "the window's own answers"),
    ("/ui/ready", "POST", "the window's own answers"),
    ("/ui/ticket", "POST", "a ticket that opens a window"),
    ("/ui/snapshot/{id}", "POST", "the window's own answers"),
    ("/seccheck", "GET", SECCHECK),
    ("/seccheck/settings/confirm", "POST", SECCHECK),
    ("/seccheck/targets", "POST", SECCHECK),
    ("/seccheck/targets/{id}", "DELETE", SECCHECK),
    ("/seccheck/targets/{id}/verify", "POST", SECCHECK),
    ("/seccheck/targets/{id}/run", "POST", SECCHECK),
    ("/seccheck/targets/{id}/decoys", "POST", SECCHECK),
    ("/seccheck/targets/{id}/audit", "POST", SECCHECK),
    ("/seccheck/targets/{id}/cloud-code", "POST", SECCHECK),
    ("/seccheck/targets/{id}/decoys", "DELETE", SECCHECK),
    ("/seccheck/runs/{id}/stop", "POST", SECCHECK),
    ("/seccheck/runs/{id}", "GET", SECCHECK),
    ("/seccheck/findings", "GET", SECCHECK),
    ("/seccheck/guide", "GET", SECCHECK),
    ("/seccheck/findings/{id}/state", "POST", SECCHECK),
    ("/seccheck/findings/{id}/evidence/{sha}", "GET", SECCHECK),
    ("/seccheck/findings/{id}/retest", "POST", SECCHECK),
    ("/seccheck/findings/{id}/ticket", "POST", SECCHECK),
    ("/seccheck/findings/{id}/export", "GET", SECCHECK),
    ("/seccheck/targets/{id}/export", "GET", SECCHECK),
    ("/voice/start", "POST", "the desktop's own microphone"),
    ("/voice/mute", "POST", "the desktop's own microphone"),
    ("/voice/listen-start", "POST", "the desktop's own microphone"),
    ("/voice/listen-marker", "POST", "the desktop's own microphone"),
    ("/calendar/connect", "POST", "a sign-in that comes back to this machine"),
    ("/mcp/servers/{name}/oauth/start", "POST", "a sign-in that comes back to this machine"),
    ("/mcp/servers/{name}/oauth/client", "POST", "a sign-in that comes back to this machine"),
    ("/mcp/servers/{name}/oauth/wait", "POST", "a sign-in that comes back to this machine"),
    ("/extension/pairing-code", "POST", "pairing of the browser extension"),
    ("/remote/key", "POST DELETE", REMOTE_ITSELF),
    ("/remote/settings", "PUT", REMOTE_ITSELF),
    ("/remote/pairing-code", "POST DELETE", REMOTE_ITSELF),
];

static CLASSES: LazyLock<HashMap<(&'static str, &'static str), Class>> = LazyLock::new(|| {
    let mut all: HashMap<_, _> = BY_BODY.iter().map(|row| (*row, Class::Body)).collect();
    all.extend(BY_HANDLER.iter().map(|row| (*row, Class::Handler)));
    for (path, pass, step_up) in rows() {
        all.extend(pass.split_whitespace().map(|m| ((path, m), Class::Pass)));
        all.extend(step_up.split_whitespace().map(|m| ((path, m), Class::StepUp)));
    }
    // Last, so a route that is by mistake in both tables is refused.
    for (path, methods, what) in REFUSED {
        all.extend(methods.split_whitespace().map(|m| ((*path, m), Class::Refused(what))));
    }
    all
});

/// The decided class of a matched route (`/api/tasks/{id}`); `None` when nobody decided.
pub fn decided(method: &str, route: &str) -> Option<Class> {
    let method = if method == "HEAD" { "GET" } else { method };
    CLASSES.get(&(route.strip_prefix("/api")?, method)).copied()
}

/// The class a request gets: a route nobody decided about is refused.
pub fn of(method: &str, route: &str) -> Class {
    decided(method, route).unwrap_or(Class::Refused(UNDECIDED))
}

/// Whether a request that would be sent like this may need a Step-up: only for whether a challenge is made. What the request really is, is
/// judged when it comes, from the route the router matched, so a wrong word here lets nothing run.
pub fn may_need_step_up(method: &str, target: &str) -> bool {
    let path = target.split('?').next().unwrap_or_default();
    let Some(path) = path.strip_prefix("/api").filter(|p| p.starts_with('/')) else { return false };
    let parts: Vec<&str> = path.split('/').collect();
    let is = |row: &str| {
        let row: Vec<&str> = row.split('/').collect();
        row.len() == parts.len() && row.iter().zip(&parts).all(|(r, p)| r == p || (r.starts_with('{') && !p.is_empty()))
    };
    BY_BODY.iter().chain(BY_HANDLER).any(|(row, m)| *m == method && is(row)) || rows().any(|(row, _, step_up)| step_up.split_whitespace().any(|m| m == method) && is(row))
}

/// Whether a refusal counts toward the ten failures that unpair a device (section 8.4): what the table of refused rows names. A wrong method,
/// an unknown route and one nobody decided about are refused all the same, and are more often an older or newer app than an attack.
pub fn counts(what: &str) -> bool {
    what != UNDECIDED
}

/// The class of a route of `BY_BODY` with this body. The body is read with the parser of the handler, so both see the same keys.
pub fn of_body(route: &str, body: &[u8]) -> Class {
    let asked = || serde_json::from_slice::<Value>(body).ok();
    let harmless = match route {
        "/api/settings" => return of_settings(body),
        // Off only takes something from the agent.
        "/api/skills/{name}/enabled" => asked().is_some_and(|b| b.get("enabled") == Some(&Value::Bool(false))),
        // A coder profile can be one that skips the checks of its tool.
        "/api/projects/{name}" => asked().is_some_and(|b| b.as_object().is_some_and(|b| !b.contains_key("coderProfile"))),
        // A yes starts the workers of the run.
        "/api/runs/{id}/plan" => asked().is_some_and(|b| b.get("action") == Some(&Value::String("reject".into()))),
        _ => false,
    };
    if harmless {
        Class::Pass
    } else {
        Class::StepUp
    }
}

fn of_settings(body: &[u8]) -> Class {
    // Not JSON: the handler answers 400 and changes nothing.
    let Ok(patch) = serde_json::from_slice::<Value>(body) else { return Class::Pass };
    let Value::Object(keys) = &patch else { return Class::StepUp };
    if keys.contains_key("remote") {
        return Class::Refused(REMOTE_ITSELF);
    }
    // security-checks.md section 4: not even a Step-up opens it.
    if keys.contains_key("seccheck") {
        return Class::Refused(SECCHECK);
    }
    use crate::settings_tool::keys::{leaves, lets_pictures_out, path_get, touches_protected, widens};
    let protected = leaves(&patch).iter().any(|leaf| touches_protected(leaf) || widens(leaf) || lets_pictures_out(leaf, path_get(&patch, leaf)));
    if protected {
        Class::StepUp
    } else {
        Class::Pass
    }
}
