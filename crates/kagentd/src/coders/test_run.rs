//! The Test of Settings -> Coding agents (coders.md section 6). `{tool}` alone is the version probe; `{tool, run: true}` starts
//! one short job with the `plan` profile in a new temporary folder. That is a real run on the owner's subscription: it is the
//! owner's word, never automatic and never a test.

use std::time::{Duration, Instant};

use kagent_core::agent::children::CoderTool;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::adapter::Event;
use super::{profiles, runner, Coders};

const PROMPT: &str = "Reply with the single word OK.";
const LIMIT: Duration = Duration::from_secs(60);

/// A new, empty folder for the one test job, removed when the test ends (also on an early return).
struct TempFolder(std::path::PathBuf);

impl TempFolder {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("kagent-coder-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub tool: String,
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub state: Option<super::probe::State>,
    pub ok: Option<bool>,
    pub seconds: Option<u64>,
    pub reply: Option<String>,
    pub error: Option<String>,
}

impl Coders {
    pub async fn test(self: &std::sync::Arc<Self>, tool: CoderTool, run: bool) -> TestResult {
        let me = self.clone();
        let state = tokio::task::spawn_blocking(move || me.tool_state(tool, true)).await.unwrap_or_else(|_| super::probe::ToolState { tool: tool.id().into(), label: tool.label().into(), state: super::probe::State::NotSupported, installed: false, path: None, version: None, install_link: None, reason: Some("the probe did not finish".into()) });
        let mut out = TestResult { tool: tool.id().into(), installed: state.installed, path: state.path.clone(), version: state.version.clone(), state: Some(state.state), ..Default::default() };
        if let Some(why) = state.refusal() {
            out.error = Some(why);
            return out;
        }
        if run {
            self.test_run(tool, &mut out).await;
        }
        out
    }

    async fn test_run(&self, tool: CoderTool, out: &mut TestResult) {
        let Some(profile) = profiles::builtin(&[tool]).into_iter().find(|p| p.tool == tool && p.mode == kagent_core::agent::children::CoderMode::Plan) else { return };
        let dir = match TempFolder::new() {
            Ok(d) => d,
            Err(e) => return out.error = Some(format!("no temporary folder: {e}")),
        };
        let run_id = uuid::Uuid::new_v4().to_string();
        let (argv, env, _) = match runner::prepare(self, &profile, None, &run_id, None) {
            Ok(p) => p,
            Err(e) => return out.error = Some(e),
        };
        let Some(adapter) = self.adapter(tool) else { return };
        let started = Instant::now();
        let mut child = match runner::spawn(&argv, &env, dir.path()) {
            Ok(c) => c,
            Err(e) => return out.error = Some(format!("could not be started: {e}")),
        };
        let pid = child.id().unwrap_or(0);
        runner::send_job(&mut child, PROMPT.into());
        let stderr = runner::keep_stderr(&mut child);
        let mut lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
        let (mut reply, mut plain, mut any, mut verdict) = (String::new(), String::new(), false, None);
        let deadline = tokio::time::sleep(LIMIT);
        tokio::pin!(deadline);
        let timed_out = loop {
            tokio::select! {
                line = lines.next_line() => match line {
                    Ok(Some(line)) => match adapter.parse_line(&line) {
                        Some(events) => {
                            any = true;
                            for e in events {
                                match e {
                                    Event::Text(t) => reply = t,
                                    Event::Final(v) => verdict = Some(v),
                                    Event::Error(m) => out.error = Some(m),
                                    _ => {}
                                }
                            }
                        }
                        None => plain.push_str(&format!("{line}\n")),
                    },
                    _ => break false,
                },
                _ = &mut deadline => break true,
            }
        };
        if timed_out {
            runner::kill(pid).await;
        }
        let exit = tokio::time::timeout(Duration::from_secs(5), child.wait()).await.ok().and_then(Result::ok).and_then(|s| s.code());
        let tail = tokio::time::timeout(Duration::from_secs(2), stderr).await.ok().and_then(Result::ok).unwrap_or_default();
        out.seconds = Some(started.elapsed().as_secs());
        let verdict = verdict.or_else(|| if !any && exit == Some(0) { adapter.plain_verdict(&plain) } else { None });
        match (timed_out, verdict) {
            (true, _) => out.error = Some("no answer within 60 seconds".into()),
            (false, Some(v)) if v.ok => {
                out.ok = Some(true);
                out.reply = Some((self.redact)(if v.text.is_empty() { &reply } else { &v.text }));
            }
            (false, v) => {
                out.ok = Some(false);
                let why = v.and_then(|v| v.error).or_else(|| out.error.take()).unwrap_or_else(|| {
                    let tail = tail.trim();
                    if tail.is_empty() { format!("the tool ended without an answer (exit {})", exit.map_or("signal".into(), |c| c.to_string())) } else { format!("the tool exited at once: {}", kagent_core::agent::children::cut(tail, 600)) }
                });
                out.error = Some((self.redact)(&why));
            }
        }
    }
}
