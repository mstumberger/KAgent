//! File tools: read_file, list_dir, search_files (tools.md section 4).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use super::exec::exec;
use super::parse;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

/// A workflow worker's reads (workflows.md section 29.6).
mod worker;

pub(crate) fn expand(path: &str) -> String {
    // A bare `~` is the home folder too (a model passes it as the default of `search_files`).
    if let Some(rest) = path.strip_prefix("~/").or_else(|| (path == "~").then_some("")) {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::Path::new(&home).join(rest).to_string_lossy().to_string();
        }
    }
    path.to_string()
}

// ---------------------------------------------------------------- read_file

pub struct ReadFile {
    contract: ToolContract,
    /// Whether a path is one of KAgent's credential files, which the agent never reads
    /// (token-guard.md).
    credential: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

impl ReadFile {
    pub fn new() -> Self {
        Self::with_credential_check(Arc::new(crate::agent::hooks::protect::is_credential))
    }

    /// With a check of the caller's (a test's).
    pub fn with_credential_check(credential: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> Self {
        Self {
            contract: ToolContract::read_only(
                "read_file",
                "Read a text file with line numbers. Use list_dir or search_files first when you do not know the exact path.",
                json!({"type":"object","required":["path"],"properties":{
                    "path":{"type":"string","description":"absolute or ~/..."},
                    "start_line":{"type":"integer","description":"1-based, default 1"},
                    "max_lines":{"type":"integer","description":"default 200, max 400"}
                }}),
            )
            .timeout(10_000, 30_000),
            credential,
        }
    }
}

impl Default for ReadFile {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct ReadArgs {
    path: Option<String>,
    start_line: Option<usize>,
    max_lines: Option<usize>,
}

#[async_trait]
impl Tool for ReadFile {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: ReadArgs = parse(input)?;
        let Some(path) = args.path.as_deref().filter(|p| !p.is_empty()) else {
            return Ok(ToolOutput::error("path is required"));
        };
        let typed = path;
        let mut path = expand(path);
        if (self.credential)(&path) && crate::agent::hooks::protect::is_waiting_capture(&path) {
            return Ok(ToolOutput::error(format!(
                "{path}: refused, the file is a page captured from the browser that waits for the owner's review. No model reads it before the owner accepts it in Settings -> Memory."
            )));
        }
        if (self.credential)(&path) {
            return Ok(ToolOutput::error(format!(
                "{path}: refused, the file holds a KAgent credential (the API token or a secret). The agent never reads it. If you need something from it, ask the owner."
            )));
        }
        // A workflow worker never reads what the deny list hides, checked on what was opened (workflows.md section 29.6).
        let wbox = crate::sandbox::worker::WorkerBox::current();
        let read = match &wbox {
            Some(b) => match worker::read(b, typed).await {
                Ok((real, bytes)) => {
                    path = real;
                    Ok(bytes)
                }
                Err(why) => return Ok(ToolOutput::error(why)),
            },
            None => tokio::fs::read(&path).await,
        };
        let bytes = match read {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ToolOutput::error(format!("{path}: not found")))
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Ok(ToolOutput::error(format!(
                    "{path}: permission denied (root-only paths need the read_root helper, stage S8)"
                )))
            }
            Err(e) => return Ok(ToolOutput::error(format!("{path}: {e}"))),
        };
        // The session now knows this file as it is: a later change on disk is a note (agent-loop.md C.2).
        super::seen::remember(&ctx.session_id, &path);
        let head: &[u8] = &bytes[..bytes.len().min(8192)];
        if head.contains(&0) {
            let kind = file_type(&path).await;
            return Ok(ToolOutput::ok(format!("binary file, {} bytes, type: {}", bytes.len(), kind)));
        }
        let text = String::from_utf8_lossy(&bytes);
        let total = text.lines().count().max(1);
        let start = args.start_line.unwrap_or(1).max(1);
        let max = args.max_lines.unwrap_or(200).clamp(1, 400);
        let mut out = format!("{path} ({total} lines total)\n");
        for (i, line) in text.lines().enumerate().skip(start - 1).take(max) {
            out.push_str(&format!("{}\t{}\n", i + 1, crate::util::truncate_str(line, 2000)));
        }
        if start + max <= total {
            out.push_str(&format!("... {} more lines below; raise start_line\n", total - start - max + 1));
        }
        Ok(ToolOutput::ok(out))
    }
}

async fn file_type(path: &str) -> String {
    let out = crate::footprint::tokio_command("file")
        .arg("-b")
        .arg(path)
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    out
}

// ---------------------------------------------------------------- list_dir

pub struct ListDir {
    contract: ToolContract,
}

impl ListDir {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "list_dir",
                "List a directory: type, size, mtime, name; directories first.",
                json!({"type":"object","required":["path"],"properties":{
                    "path":{"type":"string"},
                    "hidden":{"type":"boolean","description":"include dotfiles, default false"},
                    "limit":{"type":"integer","description":"default 200, max 500"}
                }}),
            )
            .timeout(10_000, 30_000),
        }
    }
}

impl Default for ListDir {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct ListArgs {
    path: Option<String>,
    hidden: Option<bool>,
    limit: Option<usize>,
}

#[async_trait]
impl Tool for ListDir {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: ListArgs = parse(input)?;
        let Some(path) = args.path.as_deref().filter(|p| !p.is_empty()) else {
            return Ok(ToolOutput::error("path is required"));
        };
        let wbox = crate::sandbox::worker::WorkerBox::current();
        let opened = match &wbox {
            Some(b) => match worker::open(b, path, false).await {
                Ok(o) => Some(o),
                Err(why) => return Ok(ToolOutput::error(why)),
            },
            None => None,
        };
        let path = opened.as_ref().map_or_else(|| expand(path), |o| o.real.display().to_string());
        let at = opened.as_ref().map_or_else(|| std::path::PathBuf::from(&path), |o| o.own_path());
        let mut rd = match tokio::fs::read_dir(&at).await {
            Ok(rd) => rd,
            Err(e) => return Ok(ToolOutput::error(format!("{path}: {e}"))),
        };
        let hidden = args.hidden.unwrap_or(false);
        let mut rows = Vec::new();
        while let Ok(Some(entry)) = rd.next_entry().await {
            let name = entry.file_name().to_string_lossy().to_string();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let meta = match entry.metadata().await {
                Ok(m) => m,
                Err(_) => continue,
            };
            let kind = if meta.is_dir() { 'd' } else if meta.is_symlink() { 'l' } else { 'f' };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let date = chrono::DateTime::from_timestamp(mtime as i64, 0)
                .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_else(|| "?".into());
            let size = if kind == 'd' { String::new() } else { human_size(meta.len()) };
            rows.push((kind, name.clone(), size, date, name.to_lowercase()));
        }
        rows.sort_by(|a, b| (a.0 != 'd', &a.4).cmp(&(b.0 != 'd', &b.4)));
        let limit = args.limit.unwrap_or(200).clamp(1, 500);
        let total = rows.len();
        let mut out = format!("{path} ({total} entries)\n");
        for (kind, name, size, date, _) in rows.into_iter().take(limit) {
            out.push_str(&format!("{kind} {size:>9} {date} {name}\n"));
        }
        if total > limit {
            out.push_str(&format!("... {} more entries\n", total - limit));
        }
        Ok(ToolOutput::ok(out))
    }
}

fn human_size(n: u64) -> String {
    if n < 1024 {
        format!("{n}B")
    } else if n < 1024 * 1024 {
        format!("{:.1}K", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1}M", n as f64 / 1048576.0)
    } else {
        format!("{:.1}G", n as f64 / 1073741824.0)
    }
}

// ---------------------------------------------------------------- search_files

pub struct SearchFiles {
    contract: ToolContract,
    /// The folder a search from above leaves out: where the exports of runs are written (`doors::data::EXPORTS`).
    exports: std::path::PathBuf,
}

impl SearchFiles {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "search_files",
                "Search file contents with a regex (ripgrep when installed, else grep -rnE). Returns file:line:match rows.",
                json!({"type":"object","required":["pattern"],"properties":{
                    "pattern":{"type":"string","description":"regex"},
                    "path":{"type":"string","description":"default ~"},
                    "glob":{"type":"string","description":"file glob, e.g. *.conf"},
                    "max_results":{"type":"integer","description":"default 100, max 200"}
                }}),
            )
            .timeout(30_000, 120_000),
            exports: expand(crate::doors::data::EXPORTS).into(),
        }
    }

    #[cfg(test)]
    fn leaving_out(exports: &std::path::Path) -> Self {
        Self { exports: exports.to_path_buf(), ..Self::new() }
    }
}

/// How the rows of a search of `path` begin that come from `exports`, when that folder is under it.
fn rows_under(path: &str, exports: &std::path::Path) -> Option<String> {
    let (top, inner) = (std::fs::canonicalize(path).ok()?, std::fs::canonicalize(exports).ok()?);
    let rest = inner.strip_prefix(&top).ok().filter(|r| !r.as_os_str().is_empty())?;
    Some(format!("{}/", std::path::Path::new(path).join(rest).display()))
}

impl Default for SearchFiles {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct SearchArgs {
    pattern: Option<String>,
    path: Option<String>,
    glob: Option<String>,
    max_results: Option<usize>,
}

#[async_trait]
impl Tool for SearchFiles {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: SearchArgs = parse(input)?;
        let Some(pattern) = args.pattern.as_deref().filter(|p| !p.is_empty()) else {
            return Ok(ToolOutput::error("pattern is required"));
        };
        let wbox = crate::sandbox::worker::WorkerBox::current();
        // A worker searches its task's folder by default; a folder that holds the deny list (the home folder) is refused (section 29.6).
        let opened = match &wbox {
            Some(b) => match worker::open(b, args.path.as_deref().unwrap_or("."), true).await {
                Ok(o) => Some(o),
                Err(why) => return Ok(ToolOutput::error(why)),
            },
            None => None,
        };
        // The real path: `rows_under` compares the rows with it (`/home/me//` names the same folder).
        let real = |p: String| std::fs::canonicalize(&p).map_or(p, |real| real.display().to_string());
        let path = opened.as_ref().map_or_else(|| real(expand(args.path.as_deref().unwrap_or("~"))), |o| o.real.display().to_string());
        let target = opened.as_ref().map_or_else(|| path.clone(), |o| o.child_path());
        if !pattern.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
            return Ok(ToolOutput::error("pattern must be plain ASCII"));
        }
        let max = args.max_results.unwrap_or(100).clamp(1, 200);
        // The exports under the searched folder are left out (routes.md 12.12.4).
        let skip = rows_under(&path, &self.exports);
        let r = if super::exec::which("rg") {
            let mut argv = vec!["rg".to_string(), "-n".into(), "--no-heading".into(), "-m".into(), "5".into()];
            if let Some(g) = &args.glob {
                argv.push("-g".into());
                argv.push(g.clone());
            }
            // After the model's own glob, so that one cannot bring the folder back.
            if skip.is_some() {
                let last: std::path::PathBuf = self.exports.components().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect();
                argv.push("-g".into());
                argv.push(format!("!**/{}/**", last.display()));
            }
            argv.push("--".into());
            argv.push(pattern.to_string());
            argv.push(target.clone());
            exec(&ctx, &argv).run().await
        } else {
            let mut argv = vec!["grep".to_string(), "-rnE".into()];
            if let Some(g) = &args.glob {
                argv.push("--include".into());
                argv.push(g.clone());
            }
            argv.push("--".into());
            argv.push(pattern.to_string());
            argv.push(target.clone());
            exec(&ctx, &argv).run().await
        };
        let mut r = match r {
            Ok(r) => r,
            Err(e) => return Ok(ToolOutput::error(format!("error: {e:#}"))),
        };
        // Output over the cap keeps its end: its first line is the rest of a row, which no longer names its file.
        if r.stdout.len() >= ctx.max_output_bytes * 4 {
            r.stdout = r.stdout.split_once('\n').map_or_else(String::new, |(_, rest)| rest.to_string());
        }
        // The rows name the folder that was opened by its real path, not by the descriptor the search went through.
        if target != path {
            r.stdout = r.stdout.replace(&target, &path);
            r.stderr = r.stderr.replace(&target, &path);
        }
        drop(opened);
        // What holds for grep too: its `--exclude-dir` takes only a bare folder name.
        if let Some(skip) = &skip {
            r.stdout = r.stdout.split_inclusive('\n').filter(|l| !l.starts_with(skip.as_str())).collect();
        }
        Ok(search_output(pattern, &path, &r, max))
    }
}

/// What `search_files` answers for the search's result. rg and grep both exit 1 for "no
/// matches" and 2 for an error (an unreadable folder, a bad pattern): an error is said
/// as one, with the matches found before it.
fn search_output(pattern: &str, path: &str, r: &super::exec::ExecResult, max: usize) -> ToolOutput {
    // Rows from one of KAgent's credential files are left out (token-guard.md).
    let all: Vec<&str> = r.stdout.lines().filter(|l| !l.trim().is_empty() && !credential_line(l)).collect();
    let lines: Vec<&str> = all.iter().copied().take(max).collect();
    let failed = r.timed_out || !matches!(r.code, Some(0) | Some(1));
    let problem = || {
        let errors: Vec<&str> = r.stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let shown: Vec<&str> = errors.iter().take(3).map(|l| crate::util::truncate_str(l, 200)).collect();
        let more = if errors.len() > 3 { format!(" (and {} more)", errors.len() - 3) } else { String::new() };
        let why = if r.timed_out { "timed out".to_string() } else { format!("exit {}", r.code.map_or("?".into(), |c| c.to_string())) };
        if shown.is_empty() { why } else { format!("{why}: {}{more}", shown.join("; ")) }
    };
    if lines.is_empty() {
        return if failed {
            ToolOutput::error(format!("the search for /{pattern}/ in {path} failed ({}); this is not \"no matches\"", problem()))
        } else {
            ToolOutput::error(format!("no matches for /{pattern}/ in {path}"))
        };
    }
    let mut out = if all.len() > max { format!("{} matches for /{pattern}/ in {path} (first {max} shown)\n", all.len()) } else { format!("{} matches for /{pattern}/ in {path}\n", lines.len()) };
    for l in lines {
        out.push_str(crate::util::truncate_str(l, 400));
        out.push('\n');
    }
    out.push_str(&crate::util::more_note(all.len(), max, "narrow the pattern or the path, or raise max_results"));
    if failed {
        out.push_str(&format!("The search did not finish cleanly ({}): there may be more matches in what it could not read.\n", problem()));
    }
    ToolOutput::ok(out)
}

/// Whether a `file:line:match` row of `search_files` comes from one of KAgent's credential files.
fn credential_line(line: &str) -> bool {
    line.split(':').next().is_some_and(crate::agent::hooks::protect::is_credential)
}

#[cfg(test)]
mod tests;
