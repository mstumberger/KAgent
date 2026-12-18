//! The process of a coder run (coders.md section 2): its command (an allow list of the environment, a login shell and a systemd
//! scope when asked), its own process group, the job on stdin, stdout line by line into `Feed`, stderr kept for a failure, the
//! time limit, Stop, and the run record. The end is `Agent::coder_ended`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderJob, CoderMode, CoderProfile, CoderTool};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::adapter::{ResumeSpec, RunSpec};
use super::feed::Feed;
use super::lines::{BoundedLines, Line};
use super::{env, Coders, Live};

/// The record of a running run (config.md section 11): what a daemon that starts later needs to find and end it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub pid: Option<u32>,
    pub started_at: DateTime<Utc>,
    pub daemon_pid: u32,
    pub parent: String,
    pub title: String,
    pub profile: String,
    pub project: String,
    /// The tool's command, to check that a pid found later is still that program.
    pub command: String,
    /// The run had ended and KAgent was doing its end (the commit, the review) when it stopped: not an interrupted run.
    #[serde(default)]
    pub ended: bool,
}

pub fn record_path(data: &Path, id: &str) -> PathBuf {
    data.join("coders").join(format!("{id}.json"))
}

/// The run ended: its record says so until the end commit and the review are done (section 8.5).
fn mark_ended(data: &Path, id: &str) {
    let path = record_path(data, id);
    if let Some(mut r) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Record>(&t).ok()) {
        r.ended = true;
        write_record(data, &r);
    }
}

pub fn write_record(data: &Path, record: &Record) {
    let path = record_path(data, &record.id);
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(data));
    if let Ok(text) = serde_json::to_string(record) {
        let _ = std::fs::write(&path, text);
    }
}

/// The command line and environment of a run of `profile` on `project` (nothing is started).
pub fn prepare(coders: &Coders, profile: &CoderProfile, model: Option<&str>, run_id: &str, mcp_config: Option<&Path>) -> Result<Prepared, String> {
    prepare_wrapped(coders, profile, model, run_id, mcp_config, None, |a| a)
}

/// As `prepare`, with `wrap` around the agent's command inside its scope (the files-only box, workflows.md section 29.7).
pub fn prepare_wrapped(coders: &Coders, profile: &CoderProfile, model: Option<&str>, run_id: &str, mcp_config: Option<&Path>, resume: Option<ResumeSpec>, wrap: impl FnOnce(Vec<String>) -> Vec<String>) -> Result<Prepared, String> {
    let cfg = coders.settings();
    let adapter = coders.adapter(profile.tool).ok_or_else(|| format!("no adapter for {}", profile.tool.label()))?;
    let research = profile.mode == CoderMode::Research;
    if research && (profile.tool != CoderTool::Claude || mcp_config.is_none()) {
        return Err("only Claude Code researches this machine, with KAgent's MCP configuration".into());
    }
    // Again where the command is made: only a canonical UUID reaches it, and only for a tool that resumes (coders.md section 7.3).
    if let Some(r) = resume {
        if research || !kagent_core::agent::children::history::is_session_id(r.id) || !matches!(profile.tool, CoderTool::Claude | CoderTool::Codex) || !r.folder.is_absolute() {
            return Err(format!("{} cannot resume this conversation", profile.tool.label()));
        }
    }
    let binary = super::probe::find(cfg.binary(profile.tool), adapter.command()).unwrap_or_else(|| PathBuf::from(adapter.command()));
    let deny = [coders.config.clone(), coders.data.clone()];
    let mut launch = adapter.launch(&RunSpec { profile, model, run_id, deny: &deny, mcp_config, resume });
    // A profile of the owner: the flags of the tool's fixed table, and the daemon's own value of each name the table allows. Never for
    // a research run (coders.md section 14.2): its command is fixed.
    if let Some(own) = coders.owner_profile(&profile.name).filter(|o| o.tool == profile.tool && !research) {
        launch.args = adapter.with_flags(launch.args, own.argv());
        launch.env.extend(own.env_pairs(|n| std::env::var(n).ok()));
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let systemd_run = crate::appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten();
    let description = format!("KAgent coder {}", run_id.chars().take(8).collect::<String>());
    let argv = env::command_wrapped(&binary.display().to_string(), &launch.args, cfg.login_shell, &shell, systemd_run.as_deref().map(|p| (p, description.as_str())), wrap);
    Ok((argv, env::build(std::env::vars(), &launch.env), binary))
}

pub fn spawn(argv: &[String], env: &[(String, String)], dir: &Path) -> std::io::Result<tokio::process::Child> {
    // A program that was written a moment ago may still be "busy" (ETXTBSY) while another thread forks: once more, shortly.
    match spawn_once(argv, env, dir) {
        Err(e) if e.raw_os_error() == Some(26) => {
            std::thread::sleep(Duration::from_millis(50));
            spawn_once(argv, env, dir)
        }
        other => other,
    }
}

fn spawn_once(argv: &[String], env: &[(String, String)], dir: &Path) -> std::io::Result<tokio::process::Child> {
    kagent_core::footprint::note_spawn(&argv[0]);
    Command::new(&argv[0])
        .args(&argv[1..])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
}

/// Feed the job to the tool's stdin and close it; a tool that does not read it does not hold the run.
pub fn send_job(child: &mut tokio::process::Child, text: String) {
    if let Some(mut stdin) = child.stdin.take() {
        tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
}

/// The last 2000 characters of stderr, read to its end in the background.
pub fn keep_stderr(child: &mut tokio::process::Child) -> tokio::task::JoinHandle<String> {
    let stderr = child.stderr.take();
    tokio::spawn(async move {
        let mut kept = Vec::new();
        if let Some(mut s) = stderr {
            let mut buf = [0u8; 4096];
            while let Ok(n) = s.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                kept.extend_from_slice(&buf[..n]);
                if kept.len() > 16_000 {
                    kept.drain(..kept.len() - 8_000);
                }
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// Run `job` to its end. Returns when the process is gone and the child was told (or was stopped meanwhile).
pub async fn run(coders: Arc<Coders>, job: CoderJob) {
    let Some(agent) = coders.agent() else { return };
    let live = Arc::new(Live::default());
    coders.runs.lock().unwrap().insert(job.id.clone(), live.clone());
    let started = Instant::now();
    let edits = job.profile.mode == CoderMode::Edit;
    let finish = |mut end: CoderEnd| {
        let (agent, id, coders, parent) = (agent.clone(), job.id.clone(), coders.clone(), job.parent.clone());
        let resumed = job.resume.as_ref().map(|r| r.id.clone());
        let title = job.title.clone();
        let tool = job.profile.tool;
        async move {
            coders.runs.lock().unwrap().remove(&id);
            mark_ended(&coders.data, &id);
            // KAgent's commit in the run's own worktree, and the review the report and the page carry (coders.md section 8.3).
            if let Some(review) = super::review::at_end(&agent, &id, &parent).await {
                let lines = super::review::report_lines(&review);
                if edits && !lines.is_empty() {
                    end.detail = if end.detail.trim().is_empty() { lines } else { format!("{}\n{lines}", end.detail.trim_end()) };
                }
            }
            // Only now: a daemon that stopped before the end commit leaves the record, and the next start commits (section 8.5).
            let _ = std::fs::remove_file(record_path(&coders.data, &id));
            // The tool's own conversation id, once it said it: the index names this run beside it (coders.md section 7.1). Only what the run
            // made (a new conversation, a copy): a resumed id is never noted again, so a conversation of the owner never becomes KAgent's.
            if let Some(tool_session) = agent.store().meta(&id).await.ok().and_then(|m| m.coder).and_then(|c| c.session_id).filter(|s| resumed.as_deref() != Some(s.as_str())) {
                super::history::note_made(&coders.data, &tool_session, &id, &title);
            }
            // A long run that ended, or one that failed, tells the owner once, after its end is recorded (coders.md section 8.4).
            let run = super::notice::RunEnd { id: &id, parent: &parent, tool, title: &title, ran: started.elapsed() };
            let ended = end.clone();
            agent.coder_ended(&id, end).await;
            super::notice::at_end(coders.notifier.get().cloned(), &coders.settings(), &coders.bursts, &agent, &run, &ended).await;
        }
    };
    // A research run (coders.md section 14): its empty folder, its run token and the files; all of it ends when `research` is dropped,
    // on every way out of this function.
    let research = if job.profile.mode == CoderMode::Research {
        match super::research::begin(&coders, &job.id) {
            Ok(r) => Some(r),
            Err(e) => return finish(CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(e), usage: Default::default() }).await,
        }
    } else {
        None
    };
    let folder = research.as_ref().map_or_else(|| job.project.clone(), |r| r.folder.clone());
    // A workflow worker's coding agent in the files-only box of its project (workflows.md section 29.7); no sandbox: it does not start.
    let boxed = match job.sandbox.as_ref() {
        Some(b) => match b.coder_wrap(job.profile.tool, &folder, vec![coders.config.clone(), coders.data.clone()]).await {
            Ok(w) => Some(w),
            Err(e) => return finish(CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(e), usage: Default::default() }).await,
        },
        None => None,
    };
    let wrap = move |a: Vec<String>| match boxed {
        Some(w) => w(a),
        None => a,
    };
    // A resume is checked again right before it starts (coders.md section 7.3), and the check says whether it continues a copy.
    let fork = match job.resume.as_ref() {
        Some(r) => match super::recheck::recheck(&coders, job.profile.tool, r, &folder).await {
            Ok(fork) => fork,
            Err(e) => return finish(CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(e), usage: Default::default() }).await,
        },
        None => false,
    };
    let spec = job.resume.as_ref().map(|r| ResumeSpec { id: &r.id, folder: &folder, fork });
    let (argv, env, binary) = match prepare_wrapped(&coders, &job.profile, job.model.as_deref(), &job.id, research.as_ref().map(|r| r.mcp_config.as_path()), spec, wrap) {
        Ok(p) => p,
        Err(e) => return finish(CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(e), usage: Default::default() }).await,
    };
    let Some(adapter) = coders.adapter(job.profile.tool) else { return };
    let cfg = coders.settings();
    let mut record = Record {
        id: job.id.clone(),
        pid: None,
        started_at: Utc::now(),
        daemon_pid: std::process::id(),
        parent: job.parent.clone(),
        title: job.title.clone(),
        profile: job.profile.name.clone(),
        project: folder.display().to_string(),
        command: binary.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ended: false,
    };
    write_record(&coders.data, &record);
    // Claude Code keeps the conversation under the run's id (a research run keeps none): the index knows it as KAgent's from the start.
    if job.resume.is_none() && job.profile.tool == CoderTool::Claude && job.profile.mode != CoderMode::Research {
        super::history::note_made(&coders.data, &job.id, &job.id, &job.title);
    }
    let mut child = match spawn(&argv, &env, &folder) {
        Ok(c) => c,
        Err(e) => return finish(CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(format!("{} could not be started: {e}", job.profile.tool.label())), usage: Default::default() }).await,
    };
    let pid = child.id().unwrap_or(0);
    live.pid.store(pid, Ordering::SeqCst);
    record.pid = Some(pid);
    write_record(&coders.data, &record);
    send_job(&mut child, job.text.clone());
    let stderr = keep_stderr(&mut child);
    // The redactor of a research run also knows its token (coders.md section 14.3).
    let redact: super::Redact = match research.as_ref().map(|r| r.token.clone()) {
        Some(token) => {
            let base = coders.redact.clone();
            Arc::new(move |text: &str| base(text).replace(&token, "<redacted: research run token>"))
        }
        None => coders.redact.clone(),
    };
    let mut feed = Feed::new(agent.clone(), job.id.clone(), redact, adapter, job.model.clone().unwrap_or_else(|| job.profile.model.clone()));
    // A copy gets its own id from the tool's first line; a resume in place keeps the one it continues.
    feed.session = job.resume.as_ref().filter(|_| !fork).map(|r| r.id.clone());
    feed.resumed = job.resume.is_some();
    feed.job(&job.text).await;
    let mut lines = BoundedLines::new(BufReader::new(child.stdout.take().expect("stdout is piped")));
    let limit = coders.timeout();
    #[cfg(test)]
    let fired = coders.timeout_now.lock().unwrap().clone();
    let deadline = async move {
        #[cfg(test)]
        if let Some(fired) = fired {
            return fired.notified().await;
        }
        tokio::time::sleep(limit).await
    };
    tokio::pin!(deadline);
    enum Stop {
        Eof,
        Cancelled,
        TimedOut,
    }
    let stop = loop {
        tokio::select! {
            line = lines.next() => match line {
                Ok(Some(Line::Text(line))) => feed.line(&line).await,
                // A line over the limit is counted and dropped whole (coders.md section 1.3).
                Ok(Some(Line::TooLong)) => feed.ignored += 1,
                _ => break Stop::Eof,
            },
            _ = live.cancel.cancelled() => break Stop::Cancelled,
            _ = &mut deadline => break Stop::TimedOut,
        }
    };
    match stop {
        // Stop, the kill switch and the delete of the parent ended the child already: kill, and drop what is left.
        Stop::Cancelled => {
            // A research run's token is dead before the process is (Stop, the kill switch).
            drop(research);
            kill(pid).await;
            let _ = child.wait().await;
            coders.runs.lock().unwrap().remove(&job.id);
            let _ = std::fs::remove_file(record_path(&coders.data, &job.id));
        }
        Stop::TimedOut => {
            drop(research);
            kill(pid).await;
            let _ = child.wait().await;
            let end = CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(format!("timed out after {} min", cfg.timeout_min)), usage: Default::default() };
            finish(end).await;
        }
        Stop::Eof => {
            let exit = match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
                Ok(Ok(status)) => status.code(),
                _ => {
                    kill(pid).await;
                    None
                }
            };
            let tail = tokio::time::timeout(Duration::from_secs(2), stderr).await.ok().and_then(Result::ok).unwrap_or_default();
            let mut end = feed.conclude(exit, &tail, job.profile.tool, &folder).await;
            // A research run that hit Claude Code's limit (the plan's decision 3): the chat model answers with the reset time and falls back.
            if research.is_some() && end.error.as_deref().is_some_and(|e| e.starts_with("usage limit reached")) {
                end.error = end.error.map(|e| format!("{e}. {}", super::research::LIMIT_ADVICE));
            }
            // The run has ended: its token dies now, before the report is handed on.
            drop(research);
            tracing::info!(run = %job.id, "coder run ended after {} s: {:?}", started.elapsed().as_secs(), end.status);
            finish(end).await;
        }
    }
}

/// TERM to the process group, KILL after two seconds.
pub async fn kill(pid: u32) {
    if pid == 0 {
        return;
    }
    kagent_core::tools::exec::kill_group(pid, "TERM");
    for _ in 0..40 {
        if !kagent_core::tools::exec::group_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    kagent_core::tools::exec::kill_group(pid, "KILL");
}

/// The argv, the environment and the folder of a coder run.
pub type Prepared = (Vec<String>, Vec<(String, String)>, PathBuf);
