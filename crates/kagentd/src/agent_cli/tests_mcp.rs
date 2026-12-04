//! The pure parts of `kagent mcp`: the arguments (the shapes of `claude mcp add`) and the owner's token file.

use std::os::unix::fs::PermissionsExt;

use super::mcp_args::{parse, AddSpec, Enable, LoginSpec, McpCmd};
use super::owner_token::{from_file, Problem};

fn p(args: &[&str]) -> Result<McpCmd, String> {
    parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

fn add(args: &[&str]) -> AddSpec {
    match p(args).unwrap() {
        McpCmd::Add(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_documentation_line_of_claude_parses_as_it_is_with_the_first_word_changed() {
    let s = add(&["add", "--scope", "user", "--transport", "http", "gozd", "https://gozd.example/mcp", "--header", "Authorization: Bearer abc"]);
    assert_eq!((s.name.as_str(), s.transport.as_str(), s.target.as_str(), s.scope.as_deref()), ("gozd", "http", "https://gozd.example/mcp", Some("user")));
    assert_eq!(s.headers, [("Authorization".to_string(), "Bearer abc".to_string())]);
    assert_eq!(add(&["add", "gozd", "https://x.example/m"]).transport, "http", "an address is http without the flag");
    assert_eq!(add(&["add", "--transport", "sse", "g", "https://x.example/sse"]).transport, "http", "sse is found out by the daemon");
    let stdio = add(&["add", "files", "--env", "K=v", "--", "/usr/bin/files", "--root", "/srv"]);
    assert_eq!((stdio.transport.as_str(), stdio.target.as_str(), stdio.args.clone(), stdio.env.clone()), ("stdio", "/usr/bin/files", vec!["--root".to_string(), "/srv".to_string()], vec![("K".to_string(), "v".to_string())]));
    assert_eq!(add(&["add", "-H", "X-Key: v", "-s", "local", "g", "https://x.example/m", "--local"]).local, true);
    let s = add(&["add", "g", "https://x.example/m", "--header-from-env", "Authorization=TOK", "--header-stdin", "X-Other"]);
    assert_eq!((s.headers_from_env, s.header_stdin), (vec![("Authorization".to_string(), "TOK".to_string())], vec!["X-Other".to_string()]));
}

#[test]
fn the_other_commands_and_their_errors() {
    assert_eq!(p(&["list"]).unwrap(), McpCmd::List);
    assert_eq!(p(&["get", "x"]).unwrap(), McpCmd::Get("x".into()));
    assert_eq!(p(&["remove", "x"]).unwrap(), McpCmd::Remove("x".into()));
    assert_eq!(p(&["add-json", "x", "{}"]).unwrap(), McpCmd::AddJson { name: "x".into(), json: "{}".into() });
    assert_eq!(p(&["tools", "x", "--enable", "all"]).unwrap(), McpCmd::Tools { name: "x".into(), enable: Some(Enable::All), disable: vec![] });
    assert_eq!(p(&["tools", "x", "--enable", "read-only-hinted", "--disable", "a", "b"]).unwrap(), McpCmd::Tools { name: "x".into(), enable: Some(Enable::ReadOnlyHinted), disable: vec!["a".into(), "b".into()] });
    assert_eq!(p(&["tools", "x", "--enable", "a", "b"]).unwrap(), McpCmd::Tools { name: "x".into(), enable: Some(Enable::Named(vec!["a".into(), "b".into()])), disable: vec![] });
    for bad in [&["list", "x"][..], &["get"], &["get", "a", "b"], &["add"], &["add", "x"], &["add", "x", "https://a.example/m", "extra"], &["add", "x", "y", "--header", "a:b"], &["add", "x", "https://a.example/m", "--env", "K=v"], &["add", "--transport", "ftp", "a", "b"], &["tools", "x", "--enable"], &["nothing"]] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
    assert_eq!(p(&[]).unwrap(), McpCmd::Help);
}

#[test]
fn login_and_logout_parse_and_a_secret_on_the_line_is_refused() {
    assert_eq!(p(&["login", "gozd"]).unwrap(), McpCmd::Login(LoginSpec { name: "gozd".into(), ..Default::default() }));
    let full = p(&["login", "--yes", "gozd", "--auth-on-my-network", "--client-id", "abc", "--client-secret-from-env", "SECRET", "--no-browser"]).unwrap();
    assert_eq!(full, McpCmd::Login(LoginSpec { name: "gozd".into(), yes: true, auth_local: true, client_id: Some("abc".into()), client_secret_env: Some("SECRET".into()), no_browser: true }));
    assert_eq!(p(&["logout", "gozd"]).unwrap(), McpCmd::Logout("gozd".into()));
    for bad in [&["login"][..], &["login", "a", "b"], &["login", "a", "--client-id"], &["login", "a", "--client-secret-from-env", "X"], &["login", "a", "--nope"], &["logout"]] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
    let e = p(&["login", "a", "--client-id", "x", "--client-secret", "hunter2"]).unwrap_err();
    assert!(e.contains("--client-secret-from-env") && !e.contains("hunter2"), "{e}");
}

#[test]
fn the_owners_token_file_is_private_and_never_an_agent_token() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("token");
    assert!(matches!(from_file(&file, false), Err(Problem::Missing(_, false))));
    let missing = from_file(&file, true).unwrap_err().to_string();
    assert!(missing.contains("OWNER's token") && missing.contains("agent token, which cannot"), "{missing}");
    std::fs::write(&file, "ownertoken0123\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(from_file(&file, false), Err(Problem::Open(..))));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(from_file(&file, false).unwrap(), "ownertoken0123");
    std::fs::write(&file, "at_aaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
    let refused = from_file(&file, false).unwrap_err();
    assert!(matches!(refused, Problem::AgentToken(_)) && refused.to_string().contains("never an agent's") && !refused.to_string().contains("at_aaaa"), "{refused}");
}
