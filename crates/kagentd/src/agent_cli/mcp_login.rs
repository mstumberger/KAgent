//! `kagent mcp login` (mcp-client.md section 9.11): the same routes as the page. The confirmation is shown with both origins and needs
//! the owner's yes (typed, or `--yes`); a client typed by hand comes from `--client-id` and a variable; the browser is opened with
//! `xdg-open` (as the Disk page opens a folder) and the address is printed too, for a machine without a browser; the command waits on the
//! daemon's one-time listener. No token is ever printed: the daemon never sends one.

use std::time::Duration;

use serde_json::{json, Value};

use super::client::Client;
use super::exit;
use super::mcp_args::LoginSpec;
use super::mcp_run::{fail_with, ok, Ctx};

/// The browser of the owner: `xdg-open`. In a debug build the seam `KAGENT_FAKE_BROWSER` names a file the address is written to instead,
/// so a test never opens a real browser; a release build ignores it.
pub fn open_browser(url: &str) -> bool {
    if cfg!(debug_assertions) {
        if let Some(file) = std::env::var_os("KAGENT_FAKE_BROWSER") {
            return std::fs::write(file, url).is_ok();
        }
    }
    std::process::Command::new("xdg-open").arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok()
}

fn when(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "?".into())
}

/// The sign-in line of `get` (never a token: the view has none).
pub fn state_line(s: &Value) -> Option<String> {
    let o = s.get("oauth").filter(|o| o.is_object())?;
    let name = s["name"].as_str().unwrap_or("?");
    Some(match o["state"].as_str().unwrap_or("") {
        "signed-in" => format!("signed in{}{}", o["until"].as_i64().map(|u| format!(" until {}", when(u))).unwrap_or_default(), if o["renews"] == true { ", renews itself" } else { "" }),
        "waiting" => "waiting for the browser".into(),
        _ if o["again"] == true => format!("sign in again: kagent mcp login {name}"),
        _ => format!("not signed in: kagent mcp login {name}"),
    })
}

fn list(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

pub async fn login(spec: &LoginSpec, c: &Client, ctx: &Ctx, progress: &mut impl FnMut(String)) -> (i32, String) {
    let name = &spec.name;
    let start = format!("/api/mcp/servers/{name}/oauth/start");
    let mut body = json!({});
    let mut client_sent = false;
    for _ in 0..6 {
        let r = c.post(&start, &body).await;
        if !ok(&r) {
            return fail_with(progress, &r);
        }
        let b = &r.body;
        match b["step"].as_str().unwrap_or("") {
            "confirm" => {
                progress(b["sentence"].as_str().unwrap_or("").to_string());
                let scopes = list(&b["scopes"]);
                if !scopes.is_empty() {
                    progress(format!("It asks for: {}", scopes.join(" ")));
                }
                let hosts = list(&b["localHosts"]);
                if !hosts.is_empty() && !spec.auth_local {
                    progress(format!("{} is on this machine or a local network: if that is where the sign-in server is, run again with --auth-on-my-network", hosts.join(", ")));
                    return (exit::FAILED, String::new());
                }
                if !spec.yes {
                    progress("Type yes to go on (anything else stops):".into());
                    let said = (ctx.line)().trim().to_ascii_lowercase();
                    if said != "yes" && said != "y" {
                        progress("not signed in: you did not say yes".into());
                        return (exit::FAILED, String::new());
                    }
                }
                body = json!({"approve": {"origins": b["origins"], "local": spec.auth_local}});
            }
            "client" => {
                let redirect = b["redirect"].as_str().unwrap_or("");
                let Some(id) = spec.client_id.as_deref().filter(|_| !client_sent) else {
                    progress(format!("{} does not register KAgent by itself. Register a client there with this redirect address:\n  {redirect}\nthen: kagent mcp login {name} --client-id <id> [--client-secret-from-env VAR]", b["authOrigin"].as_str().unwrap_or("The sign-in server")));
                    return (exit::FAILED, String::new());
                };
                let mut client = json!({"clientId": id});
                if let Some(var) = &spec.client_secret_env {
                    match (ctx.getenv)(var).filter(|v| !v.is_empty()) {
                        Some(secret) => client["clientSecret"] = json!(secret),
                        None => {
                            progress(format!("the variable {var} (the client secret) is not set or is empty"));
                            return (exit::FAILED, String::new());
                        }
                    }
                }
                let r = c.post(&format!("/api/mcp/servers/{name}/oauth/client"), &client).await;
                if !ok(&r) {
                    return fail_with(progress, &r);
                }
                client_sent = true;
                body = json!({});
            }
            "browser" => {
                let url = b["url"].as_str().unwrap_or("");
                progress(format!("Open this address in your browser to sign in (it waits 5 minutes):\n  {url}"));
                if !spec.no_browser && !(ctx.open)(url) {
                    progress("no browser could be opened: open the address above".into());
                }
                return wait(name, c, ctx, progress).await;
            }
            other => {
                progress(format!("the daemon answered a step KAgent does not know: {}", other.chars().take(20).collect::<String>()));
                return (exit::FAILED, String::new());
            }
        }
    }
    progress("the sign-in did not get to the browser".into());
    (exit::FAILED, String::new())
}

async fn wait(name: &str, c: &Client, ctx: &Ctx, progress: &mut impl FnMut(String)) -> (i32, String) {
    loop {
        let r = c.post(&format!("/api/mcp/servers/{name}/oauth/wait"), &json!({"seconds": 60})).await;
        if !ok(&r) {
            return fail_with(progress, &r);
        }
        match r.body["state"].as_str().unwrap_or("") {
            "waiting" => {
                tokio::time::sleep(ctx.poll.min(Duration::from_secs(1))).await;
            }
            "signed-in" => return (exit::OK, format!("signed in to {name}; it connects now (kagent mcp get {name})")),
            "cancelled" => {
                progress("the sign-in was cancelled".into());
                return (exit::FAILED, String::new());
            }
            _ => {
                progress(r.body["error"].as_str().unwrap_or("the sign-in did not finish").to_string());
                return (exit::FAILED, String::new());
            }
        }
    }
}
