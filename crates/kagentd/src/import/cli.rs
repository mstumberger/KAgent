//! `kagentd import --from claude|zcode|copilot [--since 30d] [--project <path>] [--dry-run] [--create-projects]` (import.md section 5).

use chrono::{Duration, Utc};

use super::core::{self, claude_key, Env, Request, SessionResult, Status, FILTERED};
use super::model::Source;
use super::sources::Sources;

#[derive(Debug, PartialEq)]
pub struct Args {
    pub source: Source,
    pub since_days: Option<i64>,
    pub project: Option<String>,
    pub dry_run: bool,
    pub create_projects: bool,
}

const USAGE: &str = "usage: kagentd import --from claude|zcode|copilot [--since 30d|8w|all] [--project <folder>] [--dry-run] [--create-projects]";

/// `30d`, `8w` or `all`.
pub fn parse_since(text: &str) -> Result<Option<i64>, String> {
    if text == "all" {
        return Ok(None);
    }
    let (n, unit) = text.split_at(text.len().saturating_sub(1));
    match (n.parse::<i64>(), unit) {
        (Ok(n), "d") if n > 0 => Ok(Some(n)),
        (Ok(n), "w") if n > 0 => Ok(Some(n * 7)),
        _ => Err(format!("--since takes 30d, 8w or all, not '{text}'")),
    }
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut source = None;
    let (mut since_days, mut project, mut dry_run, mut create_projects) = (None, None, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value\n{USAGE}"));
        match a.as_str() {
            "--from" => {
                let v = value("--from")?;
                source = Some(Source::parse(&v).ok_or_else(|| format!("--from is claude, zcode or copilot, not '{v}'"))?);
            }
            "--since" => since_days = parse_since(&value("--since")?)?,
            "--project" => project = Some(value("--project")?),
            "--dry-run" => dry_run = true,
            "--create-projects" => create_projects = true,
            other => return Err(format!("unknown argument '{other}'\n{USAGE}")),
        }
    }
    Ok(Args { source: source.ok_or_else(|| format!("--from is required\n{USAGE}"))?, since_days, project, dry_run, create_projects })
}

/// The request for `args`: a `--project` folder is the key of Claude Code's folder, or ZCode's directory as it is.
pub fn request(args: &Args) -> Request {
    let key = args.project.as_ref().map(|p| {
        let canon = std::fs::canonicalize(p).map(|c| c.to_string_lossy().to_string()).unwrap_or_else(|_| p.clone());
        if args.source == Source::Claude { claude_key(&canon) } else { canon }
    });
    Request { source: args.source, since: args.since_days.map(|d| Utc::now() - Duration::days(d)), projects: key.into_iter().collect(), dry_run: args.dry_run, create_projects: args.create_projects }
}

/// One line for a session, or `None` for one a filter left out (those are counted).
pub fn line(r: &SessionResult, dry_run: bool) -> Option<String> {
    if r.status == Status::Skipped && FILTERED.contains(&r.reason.as_str()) {
        return None;
    }
    let word = match (r.status, dry_run) {
        (Status::Imported, false) => "imported",
        (Status::Imported, true) => "would import",
        (Status::Updated, false) => "updated",
        (Status::Updated, true) => "would update",
        (Status::Skipped, _) => "skipped",
        (Status::Failed, _) => "failed",
    };
    let mut text = format!("{word:<12} {}  ({} messages", r.title.chars().take(60).collect::<String>(), r.messages);
    if r.bad_lines > 0 {
        text.push_str(&format!(", {} lines unreadable", r.bad_lines));
    }
    if r.cut_messages > 0 {
        text.push_str(&format!(", {} cut", r.cut_messages));
    }
    text.push(')');
    if !r.reason.is_empty() {
        text.push_str(&format!(" - {}", r.reason));
    }
    Some(text)
}

pub fn summary(results: &[SessionResult], dry_run: bool) -> String {
    let n = |s: Status| results.iter().filter(|r| r.status == s && !(s == Status::Skipped && FILTERED.contains(&r.reason.as_str()))).count();
    let left_out = results.iter().filter(|r| r.status == Status::Skipped && FILTERED.contains(&r.reason.as_str())).count();
    format!(
        "{}{} imported, {} updated, {} skipped, {} failed; {} left out by the period, the folder or because they are subagents",
        if dry_run { "dry run, nothing was written: " } else { "" },
        n(Status::Imported),
        n(Status::Updated),
        n(Status::Skipped),
        n(Status::Failed),
        left_out
    )
}

/// The project folders of the owner's settings, read without writing anything.
pub fn project_roots(config: &std::path::Path) -> Vec<String> {
    let raw = std::fs::read(config.join("settings.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    raw.and_then(|v| v.pointer("/desktop/projectRoots").and_then(|r| r.as_array().cloned())).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// The environment of an import in a data folder (`projects` canonical).
pub fn env_for(paths: &crate::paths::Paths, sources: Sources) -> Env {
    let roots = project_roots(&paths.config);
    let projects = kagent_core::tools::xdg::projects(&roots).into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    Env { sources, sessions: paths.sessions(), projects, own: vec![paths.config.clone(), paths.data.clone()], token: None }
}

pub fn run(args: &[String]) {
    let parsed = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kagentd import: {e}");
            std::process::exit(2);
        }
    };
    let env = env_for(&crate::paths::Paths::resolve(), Sources::home());
    let req = request(&parsed);
    let results = core::run(&env, &req, &mut |_, _, r| {
        if let Some(l) = line(r, parsed.dry_run) {
            println!("{l}");
        }
    });
    match results {
        Ok(results) => {
            println!("{}", summary(&results, parsed.dry_run));
            if results.iter().any(|r| r.status == Status::Failed) {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("kagentd import: {e}");
            std::process::exit(1);
        }
    }
}
