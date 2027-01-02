//! Every route of the daemon has a class for a phone (remote.md section 6.4): the walk reads the methods of every `.route(` of the owner's
//! routers. A new route without a class fails here, and at run time it is refused.

use std::collections::HashSet;

use super::class::{decided, may_need_step_up, of, of_body, rows, Class, REFUSED};
use crate::server::route_walk::owner_routes;

const METHODS: [&str; 5] = ["get", "post", "put", "delete", "patch"];

/// The methods of one `.route(` call, from the text of its handler: `get(` and `post(` as whole words. `any(` is every method.
fn methods_in(handlers: &str) -> Vec<String> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let calls = |name: &str| handlers.match_indices(&format!("{name}(")).any(|(i, _)| !handlers[..i].ends_with(word));
    METHODS.iter().filter(|m| calls(m) || calls("any")).map(|m| m.to_uppercase()).collect()
}

fn registered() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (path, handlers) in owner_routes() {
        let methods = methods_in(&handlers);
        assert!(!methods.is_empty(), "{path}: no method found in {handlers}");
        out.extend(methods.into_iter().map(|m| (m, path.clone())));
    }
    out
}

#[test]
fn every_route_and_method_has_a_class() {
    let routes = registered();
    assert!(routes.len() > 350, "{}", routes.len());
    let missing: Vec<_> = routes.iter().filter(|(m, p)| decided(m, p).is_none()).collect();
    assert!(missing.is_empty(), "decide what a phone may do with these (remote/routes.txt or remote/class.rs): {missing:#?}");
}

#[test]
fn the_tables_hold_no_route_that_is_gone_and_none_twice() {
    let real: HashSet<(String, String)> = registered().into_iter().collect();
    let lines = include_str!("routes.txt").lines().filter(|l| !l.starts_with('#')).count();
    assert_eq!(rows().count(), lines, "every line of the table is read");
    let rows = rows().flat_map(|(p, pass, step_up)| [(p, pass), (p, step_up)]).chain(REFUSED.iter().map(|(p, m, _)| (*p, *m)));
    let mut seen = HashSet::new();
    for (path, methods) in rows {
        for m in methods.split_whitespace() {
            let row = (m.to_string(), format!("/api{path}"));
            assert!(real.contains(&row), "{row:?} is no route of the daemon");
            assert!(seen.insert(row.clone()), "{row:?} is there twice");
        }
    }
}

/// remote.md section 9.2 B: these looked harmless once. A row that goes back to "passes" fails here; the whole daemon answers for every row
/// of the table in `tests/remote_door.rs`.
#[test]
fn what_sends_code_out_or_widens_what_the_agent_may_do_needs_a_step_up() {
    // The rows are data (`routes_pinned.txt`), as the table is: source walks of other modules count who names their routes in `.rs` files.
    let rows: Vec<&str> = include_str!("routes_pinned.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    assert_eq!(rows.len(), 104, "a pinned row was taken out");
    for row in rows {
        let parts: Vec<&str> = row.split_whitespace().collect();
        let [class, method, path] = parts[..] else { panic!("not a row: {row}") };
        let want = match class {
            "stepUp" => Class::StepUp,
            "pass" => Class::Pass,
            "body" => Class::Body,
            "handler" => Class::Handler,
            other => panic!("not a class: {other}"),
        };
        assert_eq!(decided(method, &format!("/api{path}")), Some(want), "{method} {path}");
    }
}

#[test]
fn what_nobody_decided_is_refused() {
    for (m, p) in [("GET", "/api/brand-new"), ("PATCH", "/api/state"), ("POST", "/api/state"), ("GET", "/state"), ("GET", "/api/tasks/t_1"), ("OPTIONS", "/api/state")] {
        assert!(matches!(of(m, p), Class::Refused(_)), "{m} {p}");
    }
    assert_eq!(of("HEAD", "/api/state"), Class::Pass);
    assert_eq!(of("PUT", "/api/settings"), Class::Body);
    // Whether a challenge is made for it: on may need one, and no other method does.
    assert!(may_need_step_up("PUT", "/api/mail-watches/mw_1a2b3c4d/enabled") && !may_need_step_up("POST", "/api/mail-watches/mw_1a2b3c4d/enabled"));
}

/// remote.md section 9.2 B: the same route changes what the agent is told or may reach, or does not.
#[test]
fn what_the_body_asks_decides() {
    let is = |route: &str, body: &str| of_body(route, body.as_bytes());
    let (switch, project, settings, plan) = ("/api/skills/{name}/enabled", "/api/projects/{name}", "/api/settings", "/api/runs/{id}/plan");
    let mail = "/api/mail-watches/{id}/enabled";
    for (route, body) in [
        (switch, r#"{"enabled":false}"#),
        (project, r#"{"name":"Tower","note":"x","hidden":true}"#),
        (settings, r#"{"memory":{"enabled":true},"desktop":{"editor":"kate"},"skills":{"indexBudgetChars":900}}"#),
        (settings, r#"{"vision":{"images":"textOnly"}}"#),
        (plan, r#"{"action":"reject","reason":"no"}"#),
        (mail, r#"{"enabled":false}"#),
        (mail, r#" { "enabled" : false } "#),
        // The handler reads the same last key.
        (mail, r#"{"enabled":true,"enabled":false}"#),
    ] {
        assert_eq!(is(route, body), Class::Pass, "{route} {body}");
    }
    for (route, body) in [
        (switch, r#"{"enabled":true}"#),
        (switch, r#"{"enabled":false,"enabled":true}"#),
        (switch, r#"{"enabled":"false"}"#),
        (switch, "{}"),
        (switch, ""),
        (project, r#"{"name":"Tower","coderProfile":"mine"}"#),
        (project, r#"{"coderProfile":""}"#),
        (project, r#"{"coder\u0050rofile":"mine"}"#),
        (project, "[]"),
        (settings, r#"{"memory":{"embeddingModel":"p::m"}}"#),
        (settings, r#"{"memory":null}"#),
        (settings, r#"{"desktop":{"projectRoots":["/"]}}"#),
        (settings, r#"{"desktop":null}"#),
        (settings, r#"{"skills":{"disabled":[]}}"#),
        (settings, r#"{"vision":{"images":"picture"}}"#),
        (settings, r#"{"vision":{"images":"textFirst"}}"#),
        (settings, r#"{"vision":{"images":null}}"#),
        (settings, r#"{"vision":null}"#),
        (settings, r#"{"vision":{}}"#),
        (settings, r#"{"seccheck":{"enabled":true}}"#),
        (settings, r#"{"seccheck":{"enabled":false}}"#),
        (settings, r#"{"ui":{"theme":"dark"},"seccheck":{"signs":{"thisPc":true}}}"#),
        (settings, r#"{"seccheck":{}}"#),
        (settings, r#"{"seccheck":null}"#),
        (plan, r#"{"action":"approve"}"#),
        (plan, r#"{"action":"reject","action":"approve"}"#),
        (plan, "{}"),
        (plan, ""),
        (mail, r#"{"enabled":true}"#),
        (mail, r#"{"enabled":true,"revision":"00"}"#),
        (mail, r#"{"enabled":false,"enabled":true}"#),
        (mail, r#"{"enabled":false,"revision":"00"}"#),
        (mail, r#"{"enabled":false,"revision":null}"#),
        (mail, r#"{"enabled":false,"name":"x"}"#),
        (mail, r#"{"enabled":"false"}"#),
        (mail, r#"{"enabled":0}"#),
        (mail, r#"{"enabled":null}"#),
        (mail, r#"{"Enabled":false}"#),
        (mail, r#"{"enabled":false} x"#),
        (mail, r#"[{"enabled":false}]"#),
        (mail, "false"),
        (mail, "{}"),
        (mail, "enabled=false"),
        (mail, ""),
        ("/api/other", r#"{"enabled":false}"#),
    ] {
        assert_eq!(is(route, body), Class::StepUp, "{route} {body}");
    }
}

#[test]
fn the_methods_of_a_route_are_read_whole() {
    assert_eq!(methods_in("get(a::list).post(b::get)"), ["GET", "POST"]);
    assert_eq!(methods_in("axum::routing::put(x).delete(y)"), ["PUT", "DELETE"]);
    assert_eq!(methods_in("budget(x)"), Vec::<String>::new());
}

/// remote.md section 3.3: no tool, agent route or other module makes, ends or reads the key; the settings routes never write `remote`.
#[test]
fn only_this_module_reaches_the_key_and_the_devices() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            match e.path() {
                p if p.is_dir() => files(&p, out),
                p if p.extension().is_some_and(|x| x == "rs") && !p.file_name().unwrap().to_string_lossy().contains("test") => out.push(p),
                _ => {}
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    files(&src, &mut all);
    files(&src.join("../../kagent-core/src/tools"), &mut all);
    assert!(all.len() > 300);
    for f in all.iter().filter(|f| !f.starts_with(src.join("remote"))) {
        let text = std::fs::read_to_string(f).unwrap();
        for word in ["remote.issue_key", "remote.revoke_key", "remote.key", "remote.devices", "/remote/key", "gateway-key.secret"] {
            assert!(!text.contains(word), "{} has {word}", f.display());
        }
    }
}
