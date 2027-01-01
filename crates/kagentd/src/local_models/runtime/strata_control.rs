//! The owner's controls of Strata (local-models.md section 13H.2): its saved services listed, started, stopped and restarted, their memory
//! freed, and a model file that is already on the disk added as a new service. Everything goes through Strata's own command
//! (`strata profile`, `strata runtime`, `strata launch`) or its loopback address; KAgent writes none of Strata's files. Owner's clicks only:
//! no tool and no route of `/api/agent/*` reaches them. What the command says is data: shown as text, never run.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use super::detect::shown;
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::router_binary::{find_binary, Binary, Owner};
use crate::local_models::LocalModels;

const READ: Duration = Duration::from_secs(30);
/// Strata reads a model file through before it plans: 25 s for 25 GB (2026-12-29).
const PLAN: Duration = Duration::from_secs(300);
const STOP: Duration = Duration::from_secs(150);
/// A big model is prepared for its engine at its first start.
const START: Duration = Duration::from_secs(3600);
const CAP: u64 = 1024 * 1024;
/// The windows the page offers.
pub const CONTEXTS: [u32; 4] = [32_768, 65_536, 131_072, 262_144];

/// The start, restart or add that runs now, or how the last one ended.
#[derive(Debug, Clone, Default)]
pub struct Op {
    pub what: &'static str,
    pub service: String,
    pub running: bool,
    pub error: Option<String>,
}

/// A saved service of Strata: a profile and the run config it names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    pub id: String,
    pub model: String,
    pub context: Option<u64>,
    pub port: Option<u16>,
    /// Model files its run config names that are gone.
    pub missing: Vec<String>,
    pub state: String,
    pub url: Option<String>,
}

impl Service {
    fn json(&self) -> Value {
        json!({"id": self.id, "name": self.id.strip_prefix("launch-").unwrap_or(&self.id), "model": self.model, "context": self.context, "port": self.port, "missing": self.missing, "state": self.state, "url": self.url})
    }

    fn at(&self) -> Option<String> {
        self.url.clone().or_else(|| self.port.map(|p| format!("http://127.0.0.1:{p}")))
    }
}

/// The first JSON value of an answer (a line for people may follow it).
pub fn first_json(text: &str) -> Option<Value> {
    serde_json::Deserializer::from_str(text.trim_start()).into_iter::<Value>().next()?.ok()
}

/// Why an answer is a failure: Strata's own words, as they may be shown.
pub fn refused(v: &Value) -> Option<String> {
    if v["ok"] == true {
        return None;
    }
    let e = &v["error"];
    let why = e["message"].as_str().or(e.as_str()).or(v["log_tail"].as_str()).unwrap_or("it gave no reason");
    Some(format!("Strata: {}", shown(why, 400)))
}

fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// What a run config says of its service; `exists` answers for a path.
pub fn of_config(id: &str, cfg: &Value, exists: impl Fn(&Path) -> bool) -> Service {
    let args: Vec<&str> = cfg["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let context = args.windows(2).find(|w| w[0] == "--max-context").and_then(|w| w[1].parse().ok());
    let model_file = |a: &&&str| a.starts_with('/') && (a.ends_with(".gguf") || a.ends_with(".strata"));
    let mut missing: Vec<String> = args.iter().filter(model_file).filter(|a| !exists(Path::new(a))).map(|a| shown(a, 300)).collect();
    missing.sort();
    missing.dedup();
    let port = cfg["port"].as_u64().and_then(|p| u16::try_from(p).ok());
    Service { id: id.into(), model: shown(cfg["model_name"].as_str().unwrap_or(""), 120), context, port, missing, state: "stopped".into(), url: None }
}

/// `strata launch --status`: the state and the address of the services that run.
pub fn with_status(list: &mut [Service], status: &Value) {
    for r in status["running"].as_array().into_iter().flatten() {
        let Some(s) = list.iter_mut().find(|s| r["profile"] == s.id.as_str()) else { continue };
        s.state = shown(r["state"].as_str().unwrap_or("unknown"), 20);
        // Only this machine's own address is ever asked.
        s.url = r["port"].as_u64().and_then(|p| u16::try_from(p).ok()).map(|p| format!("http://127.0.0.1:{p}"));
    }
}

/// The arguments that describe a file on the disk (never a shell: each is one argument).
fn own_file_args(path: &str, label: &str, context: u32, port: u16) -> Vec<String> {
    ["launch", "--model-path", path, "--custom-label", label, "--context", &context.to_string(), "--tune", "skip", "--access", "local", "--port", &port.to_string()].map(String::from).to_vec()
}

/// What the owner typed for a new service: an existing path, a plain name, one of the windows.
pub fn checked(body: &Value) -> Result<(String, String, u32), String> {
    let path = body["path"].as_str().unwrap_or("").trim();
    if !path.starts_with('/') || !Path::new(path).exists() {
        return Err("path: the full path of a .gguf or .strata file, or of a folder with one, that exists".into());
    }
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() || name.len() > 40 || name.starts_with('-') || !name.chars().all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c)) {
        return Err("name: 1 to 40 letters, digits, spaces, dots, hyphens and underscores".into());
    }
    let context = body["context"].as_u64().and_then(|c| CONTEXTS.into_iter().find(|k| u64::from(*k) == c)).ok_or("context: 32768, 65536, 131072 or 262144")?;
    Ok((path.into(), name.into(), context))
}

impl LocalModels {
    fn strata_program(&self) -> Outcome<PathBuf> {
        let home = self.dirs.home.as_deref().map(PathBuf::from).unwrap_or_default().join(".local/share");
        let data = if self.probing() { std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or(home) } else { home };
        match find_binary("strata", Some(&data.join("strata/terminal/current/bin/strata")), false, None, &Owner::of_this_process(), self.router_cfg.trust_root.as_deref()) {
            Binary::Found(p) => Ok(p),
            Binary::Refused { why, .. } => Err(Refusal::Conflict(why)),
            Binary::Missing => Err(Refusal::Conflict("Strata is not installed".into())),
        }
    }

    /// One run of Strata's command: its JSON answer. `scoped`: what it starts outlives the daemon, in a scope of its own.
    async fn strata_run(&self, args: &[String], limit: Duration, scoped: bool) -> Outcome<Value> {
        let bin = self.strata_program()?;
        let scope = scoped.then(|| self.scope_program()).flatten();
        let argv = crate::coders::env::command(&bin.display().to_string(), args, false, "/bin/sh", scope.as_deref().map(|p| (p, "Strata, started from KAgent")));
        let env = crate::coders::env::build(std::env::vars(), &[]);
        let dir = bin.parent().map(Path::to_path_buf).unwrap_or_else(|| "/".into());
        let mut child = crate::coders::runner::spawn(&argv, &env, &dir).map_err(|e| Refusal::Upstream(format!("strata could not be started ({e})")))?;
        drop(child.stdin.take());
        let pid = child.id().unwrap_or(0);
        let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
        let work = async {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            // Both are read to their end, so the command never waits on a full pipe; only the first MiB is kept.
            tokio::join!(read_capped(&mut out, &mut a), read_capped(&mut err, &mut b));
            let _ = child.wait().await;
            (String::from_utf8_lossy(&a).into_owned(), String::from_utf8_lossy(&b).into_owned())
        };
        let Ok((out, err)) = tokio::time::timeout(limit, work).await else {
            if pid > 1 {
                kagent_core::tools::exec::kill_group(pid, "TERM");
            }
            return Err(Refusal::Upstream(format!("strata {} took longer than {} s and was stopped", args.first().map(String::as_str).unwrap_or(""), limit.as_secs())));
        };
        let v = first_json(&out).ok_or_else(|| Refusal::Upstream(format!("Strata: {}", super::prove::last_line(if err.trim().is_empty() { &out } else { &err }))))?;
        match refused(&v) {
            Some(why) => Err(Refusal::Upstream(why)),
            None => Ok(v),
        }
    }

    /// Strata's saved services with their state now.
    pub(crate) async fn strata_services(&self) -> Outcome<Vec<Service>> {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (a, b) = (words(&["profile", "list", "--output", "json"]), words(&["launch", "--status", "--output", "json"]));
        let (list, status) = tokio::join!(self.strata_run(&a, READ, false), self.strata_run(&b, READ, false));
        let mut out: Vec<Service> = Vec::new();
        for p in list?["profiles"].as_array().into_iter().flatten().take(64) {
            let (Some(id), Some(source)) = (p["id"].as_str().filter(|i| valid_id(i)), p["source_config"].as_str()) else { continue };
            let small = std::fs::metadata(source).is_ok_and(|m| m.is_file() && m.len() <= CAP);
            let cfg = small.then(|| std::fs::read(source).ok()).flatten().and_then(|t| serde_json::from_slice::<Value>(&t).ok());
            out.push(match cfg {
                Some(c) => of_config(id, &c, Path::exists),
                None => Service { id: id.into(), missing: vec![shown(source, 300)], state: "stopped".into(), ..Default::default() },
            });
        }
        with_status(&mut out, &status?);
        for s in out.iter().filter(|s| !s.missing.is_empty()) {
            self.switch_off_gone(s);
        }
        Ok(out)
    }

    /// The model of a service whose files are gone is switched off in KAgent's provider of that address: never deleted, as with the
    /// router's rows (section 13.5), since a setting may name it.
    fn switch_off_gone(&self, s: &Service) {
        let Some(url) = s.at().filter(|_| !s.model.is_empty()) else { return };
        let Some(id) = super::yours::provider_at(&self.providers, &url)["id"].as_str().map(String::from) else { return };
        if !self.providers.provider(&id).is_some_and(|p| p.models.iter().any(|m| m.id == s.model && m.enabled)) {
            return;
        }
        if let Err(e) = self.providers.update(&id, |p| p.models.iter_mut().filter(|m| m.id == s.model).for_each(|m| m.enabled = false)) {
            tracing::warn!("the row of {} could not be switched off: {e}", s.model);
        }
    }

    /// `GET /api/local-models/strata`: `{services, op}`.
    pub async fn strata_view(&self) -> Outcome<Value> {
        let services: Vec<Value> = self.strata_services().await?.iter().map(Service::json).collect();
        let op = self.setup.strata.lock().unwrap().clone();
        let op = op.map(|o| json!({"what": o.what, "service": o.service, "running": o.running, "error": o.error}));
        Ok(json!({"services": services, "op": op}))
    }

    async fn strata_service(&self, id: &str) -> Outcome<(Service, Vec<Service>)> {
        let all = self.strata_services().await?;
        let one = all.iter().find(|s| s.id == id).cloned().ok_or_else(|| Refusal::Missing(format!("{} is not a service of Strata", shown(id, 80))))?;
        Ok((one, all))
    }

    /// Claims the one operation at a time.
    fn strata_begin(&self, what: &'static str, service: &str) -> Outcome<()> {
        let mut op = self.setup.strata.lock().unwrap();
        if let Some(o) = op.as_ref().filter(|o| o.running) {
            return Err(Refusal::Conflict(format!("Strata is busy with {} of {}: wait for it", o.what, o.service)));
        }
        *op = Some(Op { what, service: service.into(), running: true, error: None });
        Ok(())
    }

    fn strata_end(&self, error: Option<String>) {
        if let Some(o) = self.setup.strata.lock().unwrap().as_mut() {
            (o.running, o.error) = (false, error);
        }
    }

    /// Runs `args` after the answer; the page asks for the state meanwhile.
    fn strata_background(self: &Arc<Self>, args: Vec<String>) {
        let me = self.clone();
        tokio::spawn(async move {
            let end = me.strata_run(&args, START, true).await;
            me.strata_end(end.err().map(words));
        });
    }

    /// `POST .../strata/start {service}`: 202. One service at a time: two would share one graphics card.
    pub async fn strata_start(self: &Arc<Self>, id: &str) -> Outcome<()> {
        let (s, all) = self.strata_service(id).await?;
        if let Some(gone) = s.missing.first() {
            return Err(Refusal::Conflict(format!("a file of it is gone: {gone}")));
        }
        idle(&all)?;
        self.strata_begin("the start", id)?;
        self.strata_background(["runtime", "start", "--profile", id, "--wait", "900", "--output", "json"].map(String::from).to_vec());
        Ok(())
    }

    /// `POST .../strata/stop {service}`: 204 once it ended.
    pub async fn strata_stop(&self, id: &str) -> Outcome<()> {
        self.strata_service(id).await?;
        self.strata_begin("the stop", id)?;
        let end = self.strata_run(&["runtime", "stop", "--profile", id, "--output", "json"].map(String::from), STOP, false).await;
        self.strata_end(None);
        end.map(|_| ())
    }

    /// `POST .../strata/restart {service}`: 202.
    pub async fn strata_restart(self: &Arc<Self>, id: &str) -> Outcome<()> {
        self.strata_stop(id).await?;
        self.strata_start(id).await
    }

    /// `POST .../strata/free {service}`: the model leaves RAM and the card, the server stays; the next request loads it again.
    pub async fn strata_free(&self, id: &str) -> Outcome<()> {
        let (s, _) = self.strata_service(id).await?;
        let url = s.url.ok_or_else(|| Refusal::Conflict("it does not run: none of it is in memory".into()))?;
        let c = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60)).build().unwrap_or_default();
        let r = c.post(format!("{url}/v1/unload?wait=10")).json(&json!({})).send().await.map_err(|e| Refusal::Upstream(format!("Strata did not answer: {e}")))?;
        let status = r.status().as_u16();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        match (status, v["loaded"].as_bool()) {
            (200, Some(false)) => Ok(()),
            (401 | 403, _) => Err(Refusal::Conflict("this server wants its API key: free its memory with `strata launch --stop`".into())),
            _ => Err(Refusal::Conflict(refused(&v).unwrap_or_else(|| "Strata did not let the model go: a request may be running".into()))),
        }
    }

    async fn strata_plan_of(&self, body: &Value) -> Outcome<(Vec<String>, Value)> {
        let (path, name, context) = checked(body).map_err(Refusal::Invalid)?;
        let all = self.strata_services().await?;
        let port = (8080..=8099).find(|p| all.iter().all(|s| s.port != Some(*p)) && std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok()).ok_or_else(|| Refusal::Conflict("no free port from 8080 to 8099".into()))?;
        let args = own_file_args(&path, &name, context, port);
        let v = self.strata_run(&[args.clone(), ["--plan", "--output", "json"].map(String::from).to_vec()].concat(), PLAN, false).await?;
        let (p, d) = (&v["plan"], &v["plan"]["download"]);
        let service = p["profile"].as_str().filter(|i| valid_id(i)).ok_or_else(|| Refusal::Upstream("Strata named no service".into()))?;
        if all.iter().any(|s| s.id == service) {
            return Err(Refusal::Conflict(format!("Strata already has the service {}: choose another window", service.trim_start_matches("launch-"))));
        }
        Ok((args, json!({"service": service, "title": shown(p["model"]["title"].as_str().unwrap_or(""), 120), "port": port, "downloadGb": d["gb"], "text": shown(d["text"].as_str().unwrap_or(""), 600)})))
    }

    /// `POST .../strata/plan {path, name, context}`: what adding the file would do. Nothing is changed.
    pub async fn strata_plan(&self, body: &Value) -> Outcome<Value> {
        self.strata_plan_of(body).await.map(|(_, v)| v)
    }

    /// `POST .../strata/add {path, name, context, downloadGb}`: 202: the service is made and started. `downloadGb` is the size the owner was shown.
    pub async fn strata_add(self: &Arc<Self>, body: &Value) -> Outcome<()> {
        let (mut args, plan) = self.strata_plan_of(body).await?;
        if !body["downloadGb"].is_number() || body["downloadGb"].as_f64() != plan["downloadGb"].as_f64() {
            return Err(Refusal::Conflict(format!("look again before adding it: {}", plan["text"].as_str().unwrap_or(""))));
        }
        idle(&self.strata_services().await?)?;
        self.strata_begin("the first start", plan["service"].as_str().unwrap_or(""))?;
        args.extend(["--yes", "--no-tui", "--output", "json"].map(String::from));
        self.strata_background(args);
        Ok(())
    }
}

fn idle(all: &[Service]) -> Outcome<()> {
    match all.iter().find(|s| s.state != "stopped" && s.state != "failed") {
        Some(s) => Err(Refusal::Conflict(format!("{} runs: stop it first, one service at a time uses the graphics card", s.model))),
        None => Ok(()),
    }
}

fn words(r: Refusal) -> String {
    let (Refusal::Invalid(m) | Refusal::Conflict(m) | Refusal::Missing(m) | Refusal::Upstream(m)) = r;
    m
}

async fn read_capped(from: &mut Option<impl AsyncReadExt + Unpin>, into: &mut Vec<u8>) {
    let Some(from) = from else { return };
    let mut buf = [0u8; 8192];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let room = (CAP as usize).saturating_sub(into.len());
        into.extend_from_slice(&buf[..n.min(room)]);
    }
}
