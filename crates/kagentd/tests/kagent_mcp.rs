//! `kagent mcp` (mcp-client.md section 8.5), the real binary against a stand-in daemon on a spare port: the owner's documentation line, each
//! command's request and output, the refusal with an agent token, and that no secret is printed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const OWNER: &str = "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f";
const AGENT: &str = "at_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECRET: &str = "Bearer hunter2-secret-value";

type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

fn view() -> String {
    let tools: Vec<String> = (0..27).map(|i| format!(r#"{{"name":"t{i}","enabled":false,"readOnly":false,"readOnlyHint":{},"description":"Tool {i}\nmore"}}"#, if i % 2 == 0 { "true" } else { "null" })).collect();
    let signin = r#"{"name":"login","type":"http","url":"https://login.example/mcp","headers":[],"auth":"oauth","oauth":{"state":"signed-in","until":1893456000,"renews":true,"again":false,"authOrigin":"https://auth.example","scopes":[],"endsAt":null},"local":false,"command":"","args":[],"env":[],"enabled":true,"state":"running","error":null,"tools":[],"log":[]}"#;
    format!(r#"{{"enabled":true,"error":null,"servers":[{{"name":"gozd","type":"http","url":"https://gozd.example/mcp","headers":["Authorization"],"local":false,"command":"","args":[],"env":[],"enabled":true,"state":"running","error":null,"tools":[{}],"log":[]}},{signin}]}}"#, tools.join(","))
}

/// A daemon that answers from a small table and records (request line, authorization, body).
fn stand_in() -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut line, mut auth, mut len) = (String::new(), String::new(), 0usize);
            reader.read_line(&mut line).unwrap();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
                let low = h.to_lowercase();
                if low.starts_with("authorization:") {
                    auth = h.trim().to_string();
                }
                if let Some(n) = low.strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body).to_string();
            let line = line.trim().to_string();
            log.lock().unwrap().push((line.clone(), auth, body.clone()));
            let (status, answer) = match line.split(' ').take(2).collect::<Vec<_>>().as_slice() {
                ["GET", "/api/mcp"] => (200, view()),
                ["POST", "/api/mcp/servers"] if body.contains("\"taken\"") => (400, r#"{"error":{"code":"invalid_input","message":"a server named 'taken' exists"}}"#.to_string()),
                ["POST", "/api/mcp/servers"] if body.contains("127.0.0.1") => (400, r#"{"error":{"code":"invalid_input","message":"127.0.0.1 is on this machine: tick \"this server is on my network\" to allow it"}}"#.to_string()),
                ["POST", "/api/mcp/servers"] => (201, view()),
                ["POST", "/api/mcp/paste"] => (200, r#"{"added":["gozd"],"view":{}}"#.to_string()),
                ["POST", "/api/mcp/test"] => (200, r#"{"ok":true,"error":null,"transport":"streamable-http","serverName":"Gozd","serverVersion":"2.4.0","tools":27}"#.to_string()),
                ["POST", "/api/mcp/servers/login/oauth/start"] if body.contains("approve") => (200, r#"{"step":"browser","url":"https://auth.example/authorize?state=s&client_id=c","endsAt":1}"#.to_string()),
                ["POST", "/api/mcp/servers/login/oauth/start"] => (200, r#"{"step":"confirm","sentence":"Server login at https://login.example asks you to sign in at https://auth.example. KAgent will open your browser there.","mcpOrigin":"https://login.example","origins":["https://auth.example"],"authOrigin":"https://auth.example","tokenOrigin":null,"scopes":["files"],"localHosts":[]}"#.to_string()),
                ["POST", "/api/mcp/servers/hand/oauth/start"] if body.contains("approve") => (200, r#"{"step":"client","redirect":"http://127.0.0.1:41234/kagent-oauth/abc","authOrigin":"https://auth.example"}"#.to_string()),
                ["POST", "/api/mcp/servers/hand/oauth/start"] => (200, r#"{"step":"confirm","sentence":"Server hand ...","mcpOrigin":"https://hand.example","origins":["https://hand.example"],"authOrigin":"https://hand.example","tokenOrigin":null,"scopes":[],"localHosts":[]}"#.to_string()),
                ["POST", p] if p.ends_with("/oauth/client") => (200, r#"{"ok":true}"#.to_string()),
                ["POST", p] if p.ends_with("/oauth/wait") => (200, r#"{"state":"signed-in","error":null}"#.to_string()),
                ["POST", p] if p.ends_with("/oauth/logout") => (200, view()),
                ["POST", p] if p.ends_with("/tools") => (200, r#"{"changed":[{"name":"t0","action":"enable"},{"name":"t2","action":"enable"},{"name":"t1","action":"disable"}],"view":{}}"#.to_string()),
                ["DELETE", _] => (204, String::new()),
                ["PUT", _] => (200, view()),
                _ => (404, r#"{"error":{"code":"not_found","message":"no such route"}}"#.to_string()),
            };
            let mut s = stream;
            let _ = write!(s, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
        }
    });
    (port, seen)
}

struct Home(tempfile::TempDir);

fn home(token: Option<&str>) -> Home {
    let dir = tempfile::tempdir().unwrap();
    if let Some(t) = token {
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        let file = dir.path().join("config/token");
        std::fs::write(&file, t).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    }
    Home(dir)
}

fn kagent(h: &Home, port: u16, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kagent"));
    cmd.args(args).env_clear().env("KAGENT_HOME", h.0.path()).env("KAGENT_PORT", port.to_string()).env("HOME", h.0.path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    drop(child.stdin.take().map(|mut i| i.write_all(stdin.unwrap_or("").as_bytes())));
    child.wait_with_output().unwrap()
}

fn text(o: &Output) -> (String, String) {
    (String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

fn requests(seen: &Seen, method: &str) -> Vec<(String, String, String)> {
    seen.lock().unwrap().iter().filter(|(l, _, _)| l.starts_with(method)).cloned().collect()
}

#[test]
fn the_owners_documentation_line_adds_the_server_with_every_tool_off_and_prints_nothing_secret() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let line = ["mcp", "add", "--scope", "user", "--transport", "http", "gozd", "https://gozd.example/mcp", "--header", &format!("Authorization: {SECRET}")];
    let out = kagent(&h, port, &line, &[], None);
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let post = &requests(&seen, "POST /api/mcp/servers")[0];
    assert_eq!(post.1, format!("authorization: Bearer {OWNER}"), "the owner's token, to the page's route");
    let body: serde_json::Value = serde_json::from_str(&post.2).unwrap();
    assert_eq!(body, serde_json::json!({"name": "gozd", "type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": SECRET}, "local": false}));
    assert!(stdout.contains("27 tools, all off") && stdout.contains("kagent mcp tools gozd --enable read-only-hinted"), "{stdout}");
    assert!(stderr.contains("--scope is ignored") && stderr.contains("shell's history") && stderr.contains("--header-from-env") && stderr.contains("--header-stdin"), "{stderr}");
    assert_eq!(stderr.matches("shell's history").count(), 1, "said once");
    for (what, t) in [("stdout", &stdout), ("stderr", &stderr)] {
        assert!(!t.contains("hunter2") && !t.contains(OWNER), "{what} holds a secret: {t}");
    }
}

#[test]
fn a_secret_can_come_from_a_variable_or_stdin_and_then_the_history_is_not_mentioned() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let out = kagent(&h, port, &["mcp", "add", "gozd", "https://gozd.example/mcp", "--header-from-env", "Authorization=GOZD_TOKEN"], &[("GOZD_TOKEN", SECRET)], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out).1);
    assert!(!text(&out).1.contains("history"));
    let first: serde_json::Value = serde_json::from_str(&requests(&seen, "POST /api/mcp/servers")[0].2).unwrap();
    assert_eq!(first["headers"]["Authorization"], SECRET);
    let out = kagent(&h, port, &["mcp", "add", "gozd2", "https://gozd.example/mcp", "--header-stdin", "Authorization"], &[], Some(&format!("{SECRET}\n")));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out).1);
    let second: serde_json::Value = serde_json::from_str(&requests(&seen, "POST /api/mcp/servers")[1].2).unwrap();
    assert_eq!(second["headers"]["Authorization"], SECRET, "the newline of stdin is not part of the value");
    let out = kagent(&h, port, &["mcp", "add", "gozd3", "https://gozd.example/mcp", "--header-from-env", "Authorization=NOT_SET"], &[], None);
    assert_eq!((out.status.code(), text(&out).1.contains("NOT_SET")), (Some(1), true));
}

#[test]
fn with_only_an_agent_token_every_command_is_refused_before_a_request_and_says_why() {
    let (port, seen) = stand_in();
    // The owner's file holds an agent token.
    let h = home(Some(AGENT));
    let out = kagent(&h, port, &["mcp", "list"], &[], None);
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("OWNER's token") && stderr.contains("agent token") && !stderr.contains(AGENT), "{stderr}");
    // No owner file, and an agent token in the environment (what an outside agent has).
    let h = home(None);
    let out = kagent(&h, port, &["mcp", "add", "gozd", "https://gozd.example/mcp"], &[("KAGENT_AGENT_TOKEN", AGENT)], None);
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr.contains("agent token, which cannot add, change or test servers") && !stderr.contains(AGENT), "{stderr}");
    assert!(seen.lock().unwrap().is_empty(), "nothing was sent to the daemon");
}

#[test]
fn list_and_get_show_header_names_as_set_and_the_other_commands_make_the_pages_requests() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let (list, _) = text(&kagent(&h, port, &["mcp", "list"], &[], None));
    assert!(list.contains("gozd") && list.contains("running") && list.contains("0/27 tools on") && list.contains("Authorization: <set>"), "{list}");
    let (get, _) = text(&kagent(&h, port, &["mcp", "get", "gozd"], &[], None));
    assert!(get.contains("https://gozd.example/mcp") && get.contains("Authorization: <set>") && get.contains("hinted read-only") && get.contains("Tool 0") && !get.contains("more"), "{get}");
    assert_eq!(kagent(&h, port, &["mcp", "get", "nope"], &[], None).status.code(), Some(1));
    for (args, want) in [(&["mcp", "disable", "gozd"][..], "PUT /api/mcp/servers/gozd"), (&["mcp", "enable", "gozd"], "PUT /api/mcp/servers/gozd"), (&["mcp", "remove", "gozd"], "DELETE /api/mcp/servers/gozd"), (&["mcp", "test", "gozd"], "POST /api/mcp/test")] {
        let out = kagent(&h, port, args, &[], None);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", text(&out).1);
        assert!(seen.lock().unwrap().iter().any(|(l, _, _)| l.starts_with(want)), "{args:?}");
    }
    let bodies: Vec<String> = requests(&seen, "PUT").iter().map(|r| r.2.clone()).collect();
    assert_eq!(bodies, [r#"{"enabled":false}"#, r#"{"enabled":true}"#]);
    assert_eq!(requests(&seen, "POST /api/mcp/test")[0].2, r#"{"name":"gozd"}"#);
    let (test, _) = text(&kagent(&h, port, &["mcp", "test", "gozd"], &[], None));
    assert!(test.contains("27 tools") && test.contains("Nothing was changed"), "{test}");
}

#[test]
fn tools_switch_on_by_keyword_or_name_and_mark_nothing_read_only() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let out = kagent(&h, port, &["mcp", "tools", "gozd", "--enable", "read-only-hinted"], &[], None);
    let (stdout, _) = text(&out);
    assert!(stdout.contains("switched on: t0, t2") && stdout.contains("switched off: t1") && stdout.contains("none was marked read-only"), "{stdout}");
    kagent(&h, port, &["mcp", "tools", "gozd", "--enable", "t3", "t5", "--disable", "t1"], &[], None);
    let bodies: Vec<serde_json::Value> = requests(&seen, "POST /api/mcp/servers/gozd/tools").iter().map(|r| serde_json::from_str(&r.2).unwrap()).collect();
    assert_eq!(bodies[0], serde_json::json!({"enable": "read-only-hinted", "disable": []}));
    assert_eq!(bodies[1], serde_json::json!({"enable": ["t3", "t5"], "disable": ["t1"]}));
    assert!(bodies.iter().all(|b| b.get("readOnly").is_none()));
    let (list, _) = text(&kagent(&h, port, &["mcp", "tools", "gozd"], &[], None));
    assert!(list.contains("t0") && list.contains("hinted read-only"), "{list}");
}

#[test]
fn add_json_adds_a_program_and_a_refusal_of_the_daemon_is_the_sentence_with_exit_1() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let out = kagent(&h, port, &["mcp", "add-json", "gozd", r#"{"type":"http","url":"https://gozd.example/mcp","headers":{"Authorization":"Bearer x"}}"#], &[], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out).1);
    let paste: serde_json::Value = serde_json::from_str(&requests(&seen, "POST /api/mcp/paste")[0].2).unwrap();
    assert_eq!(paste["confirm"], true);
    assert_eq!(serde_json::from_str::<serde_json::Value>(paste["text"].as_str().unwrap()).unwrap()["name"], "gozd");
    let out = kagent(&h, port, &["mcp", "add", "taken", "https://gozd.example/mcp"], &[], None);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).1.contains("a server named 'taken' exists"));
    let out = kagent(&h, port, &["mcp", "add", "loop", "http://127.0.0.1:9/mcp"], &[], None);
    assert!(text(&out).1.contains("add --local"), "{}", text(&out).1);
    let out = kagent(&h, port, &["mcp", "add", "files", "--env", "K=v", "--", "/usr/bin/files", "--root", "/srv"], &[], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out).1);
    let body: serde_json::Value = serde_json::from_str(&requests(&seen, "POST /api/mcp/servers").last().unwrap().2).unwrap();
    assert_eq!(body, serde_json::json!({"name": "files", "type": "stdio", "command": "/usr/bin/files", "args": ["--root", "/srv"], "env": {"K": "v"}}));
}

#[test]
fn a_bad_line_is_usage_exit_2_and_nothing_is_sent() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    for bad in [&["mcp", "add"][..], &["mcp", "add", "x"], &["mcp", "bogus"], &["mcp", "get"], &["mcp", "add", "x", "https://a.example/m", "--nope", "1"], &["mcp", "add", "x", "https://a.example/m", "--header", "no colon"], &["mcp", "tools", "x", "--enable"], &["mcp", "add", "--transport", "ftp", "x", "y"]] {
        let out = kagent(&h, port, bad, &[], None);
        assert_eq!(out.status.code(), Some(2), "{bad:?}: {}", text(&out).1);
    }
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(kagent(&h, port, &["mcp"], &[], None).status.code(), Some(0), "bare mcp is the help");
}

#[test]
fn login_shows_where_the_server_sends_you_needs_a_yes_opens_the_browser_and_prints_the_address() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let opened = h.0.path().join("browser.txt");
    let fake = opened.to_str().unwrap();
    let out = kagent(&h, port, &["mcp", "login", "login"], &[("KAGENT_FAKE_BROWSER", fake)], Some("no\n"));
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("asks you to sign in at https://auth.example") && stderr.contains("It asks for: files") && stderr.contains("you did not say yes"), "{stderr}");
    assert_eq!(requests(&seen, "POST /api/mcp/servers/login/oauth/start").len(), 1, "no yes: nothing approved");
    assert!(!opened.exists(), "and no browser");
    let out = kagent(&h, port, &["mcp", "login", "login"], &[("KAGENT_FAKE_BROWSER", fake)], Some("yes\n"));
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(stdout.contains("signed in to login"), "{stdout}");
    assert!(stderr.contains("https://auth.example/authorize?state=s&client_id=c"), "the address is printed too: {stderr}");
    assert_eq!(std::fs::read_to_string(&opened).unwrap(), "https://auth.example/authorize?state=s&client_id=c", "the browser was opened (the seam)");
    let starts = requests(&seen, "POST /api/mcp/servers/login/oauth/start");
    let approve: serde_json::Value = serde_json::from_str(&starts.last().unwrap().2).unwrap();
    assert_eq!(approve, serde_json::json!({"approve": {"origins": ["https://auth.example"], "local": false}}), "exactly the origins shown");
    assert_eq!(starts.last().unwrap().1, format!("authorization: Bearer {OWNER}"));
    assert_eq!(requests(&seen, "POST /api/mcp/servers/login/oauth/wait").len(), 1);
    std::fs::remove_file(&opened).unwrap();
    let out = kagent(&h, port, &["mcp", "login", "login", "--yes", "--no-browser"], &[("KAGENT_FAKE_BROWSER", fake)], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out).1);
    assert!(!opened.exists() && text(&out).1.contains("https://auth.example/authorize"), "--no-browser: printed only");
}

#[test]
fn login_without_registration_shows_the_redirect_and_takes_a_client_id_and_a_secret_from_a_variable() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let out = kagent(&h, port, &["mcp", "login", "hand", "--yes", "--no-browser"], &[], None);
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr.contains("http://127.0.0.1:41234/kagent-oauth/abc") && stderr.contains("--client-id"), "{stderr}");
    let out = kagent(&h, port, &["mcp", "login", "hand", "--yes", "--no-browser", "--client-id", "my-id", "--client-secret-from-env", "HAND_SECRET"], &[("HAND_SECRET", "hunter2-secret")], None);
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1), "the stand-in answers the client step again, so it stops: {stdout} {stderr}");
    let client: serde_json::Value = serde_json::from_str(&requests(&seen, "POST /api/mcp/servers/hand/oauth/client")[0].2).unwrap();
    assert_eq!(client, serde_json::json!({"clientId": "my-id", "clientSecret": "hunter2-secret"}));
    assert!(!stdout.contains("hunter2") && !stderr.contains("hunter2"), "the secret is never printed");
}

#[test]
fn logout_and_get_show_the_state_and_never_a_token() {
    let (port, seen) = stand_in();
    let h = home(Some(OWNER));
    let out = kagent(&h, port, &["mcp", "logout", "login"], &[], None);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out).0.contains("signed out of login"));
    assert_eq!(requests(&seen, "POST /api/mcp/servers/login/oauth/logout").len(), 1);
    let (get, _) = text(&kagent(&h, port, &["mcp", "get", "login"], &[], None));
    assert!(get.contains("sign-in: signed in until") && get.contains("renews itself"), "{get}");
    let (list, _) = text(&kagent(&h, port, &["mcp", "list"], &[], None));
    assert!(list.contains("login") && list.contains("https://login.example/mcp"), "{list}");
    let h = home(Some(AGENT));
    let out = kagent(&h, port, &["mcp", "login", "login", "--yes"], &[], None);
    assert_eq!(out.status.code(), Some(1), "an agent token can never sign in");
    assert!(seen.lock().unwrap().iter().all(|(_, auth, _)| !auth.contains(AGENT)), "nothing was sent with it");
}
