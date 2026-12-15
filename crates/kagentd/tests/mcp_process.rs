//! The `kagentd mcp` process (agent-integration.md section 8): it has no way to the owner's token. A stand-in daemon on a spare port records
//! what the process sends; the process is the real binary, with the owner's token lying in its KAGENT_HOME.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const OWNER: &str = "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f";
const AGENT: &str = "at_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    std::fs::write(dir.path().join("config/token"), OWNER).unwrap();
    dir
}

fn spare_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn mcp(home: &std::path::Path, port: u16, env: &[(&str, &str)]) -> std::process::Child {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kagentd"));
    cmd.arg("mcp").env_clear().env("KAGENT_HOME", home).env("KAGENT_PORT", port.to_string()).env("HOME", home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().unwrap()
}

#[test]
fn without_an_agent_token_it_says_how_to_make_one_and_exits() {
    let dir = home();
    let child = mcp(dir.path(), spare_port(), &[]);
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("Settings -> Agents") && err.contains("KAGENT_AGENT_TOKEN"), "{err}");
    assert!(!err.contains(OWNER) && out.stdout.is_empty(), "the owner's token in its home was not used or shown");
}

#[test]
fn the_owners_token_is_refused_as_an_agent_token_and_never_in_the_process() {
    let dir = home();
    let out = mcp(dir.path(), spare_port(), &[("KAGENT_AGENT_TOKEN", OWNER)]).wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(err.contains("not an agent token") && !err.contains(OWNER), "{err}");
}

/// A daemon that answers every request with a status envelope and keeps the request lines and the authorization headers.
/// The (method, path) pairs the stand-in server saw.
type Seen = Arc<Mutex<Vec<(String, String)>>>;

fn stand_in() -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut line, mut auth) = (String::new(), String::new());
            reader.read_line(&mut line).unwrap();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
                if h.to_lowercase().starts_with("authorization:") {
                    auth = h.trim().to_string();
                }
            }
            log.lock().unwrap().push((line.trim().to_string(), auth));
            let body = r#"{"apiVersion":1,"ok":true,"untrusted":false,"data":{"version":"x"}}"#;
            let mut s = stream;
            let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            let mut rest = Vec::new();
            let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(50)));
            let _ = s.read_to_end(&mut rest);
        }
    });
    (port, seen)
}

#[test]
fn the_process_holds_only_an_agent_token_and_calls_only_the_agent_routes() {
    let dir = home();
    let (port, seen) = stand_in();
    let mut child = mcp(dir.path(), port, &[("KAGENT_AGENT_TOKEN", AGENT)]);
    let pid = child.id();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let ask = |stdin: &mut std::process::ChildStdin, line: &str| writeln!(stdin, "{line}").unwrap();
    ask(&mut stdin, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    ask(&mut stdin, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"kagent_status","arguments":{}}}"#);
    let (mut first, mut second) = (String::new(), String::new());
    stdout.read_line(&mut first).unwrap();
    stdout.read_line(&mut second).unwrap();
    assert!(first.contains("\"serverInfo\"") && second.contains("\"isError\":false"), "{first} {second}");
    // The environment and the arguments of the live process: no owner's token, anywhere.
    let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
    for (what, bytes) in [("environment", environ), ("arguments", cmdline)] {
        assert!(!String::from_utf8_lossy(&bytes).contains(OWNER), "the owner's token is in the {what} of the process");
    }
    drop(stdin);
    let _ = child.wait();
    // What it sent: the agent token, to the agent routes, and nothing else.
    let seen = seen.lock().unwrap().clone();
    assert!(!seen.is_empty());
    for (line, auth) in &seen {
        assert!(line.contains("/api/agent/"), "{line}");
        assert!(!line.contains("/api/tools/"), "the old route is not used: {line}");
        assert_eq!(auth, &format!("authorization: Bearer {AGENT}"), "{line}");
        assert!(!auth.contains(OWNER));
    }
}

#[test]
fn the_old_path_is_gone_from_the_source() {
    let mcp_rs = include_str!("../src/mcp.rs");
    let code = mcp_rs.split("#[cfg(test)]").next().unwrap();
    for gone in ["/api/tools/", "paths.token()", ".token()", "config/token", "Paths::resolve"] {
        assert!(!code.contains(gone), "mcp.rs still has {gone}");
    }
    let server = include_str!("../src/server.rs").split("#[cfg(test)]").next().unwrap().to_string();
    assert!(!server.contains("\"/tools/{name}/call\""), "the route of the old MCP path is gone");
    let api = include_str!("../src/api.rs");
    assert!(!api.contains("fn call_tool(") && !api.contains("mcp_gate"), "and its handler");
}
