//! Every route of the daemon has a class for a phone (remote.md section 6.4): the walk reads the methods of every `.route(` of the owner's
//! routers. A new route without a class fails here, and at run time it is refused.

use std::collections::HashSet;

use super::class::{decided, of, rows, Class, REFUSED};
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
    for (method, path) in [
        ("POST", "/runs/{id}/pushes/{task}"),
        ("POST", "/runs/{id}/pulls/{task}"),
        ("POST", "/tickets/{key}/jira/create"),
        ("POST", "/tickets/{key}/jira/update"),
        ("POST", "/time/day/{date}/log"),
        ("POST", "/coders/test"),
        ("POST", "/coders/terminal"),
        ("POST", "/skills/sources"),
        ("POST", "/skills/sources/{id}/sync"),
        ("POST", "/skills/import"),
        ("POST", "/import/commands"),
        ("POST", "/training/runs/{id}/resume"),
        ("DELETE", "/training/runs/{id}"),
    ] {
        assert_eq!(decided(method, &format!("/api{path}")), Some(Class::StepUp), "{method} {path}");
    }
    // Reading, narrowing, ending and what runs nothing stay open.
    for (method, path) in [
        ("GET", "/skills/sources"),
        ("GET", "/import/commands"),
        ("GET", "/training/runs/{id}"),
        ("DELETE", "/skills/sources/{id}"),
        ("DELETE", "/extension/keys/{id}"),
        ("DELETE", "/training/env/setup"),
        ("POST", "/mcp/servers/{name}/oauth/cancel"),
        ("POST", "/allow-list/check"),
        ("POST", "/import/instructions"),
    ] {
        assert_eq!(decided(method, &format!("/api{path}")), Some(Class::Pass), "{method} {path}");
    }
}

#[test]
fn what_nobody_decided_is_refused() {
    for (m, p) in [("GET", "/api/brand-new"), ("PATCH", "/api/state"), ("POST", "/api/state"), ("GET", "/state"), ("GET", "/api/tasks/t_1"), ("OPTIONS", "/api/state")] {
        assert!(matches!(of(m, p), Class::Refused(_)), "{m} {p}");
    }
    assert_eq!(of("HEAD", "/api/state"), Class::Pass);
    assert_eq!(of("PUT", "/api/settings"), Class::Settings);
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
