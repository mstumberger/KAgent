//! What is on this machine (import.md section 6, step 1): by counting only. Claude Code: the names, sizes and times of the files;
//! ZCode: one aggregate query. No session is read.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::core::{candidates, Env};
use super::model::Source;
use super::zcode;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScan {
    /// What a request names to choose this folder.
    pub key: String,
    /// The folder, as far as the source says it (Claude Code's folder names are the path with `/` as `-`: a guess).
    pub folder: String,
    pub exact: bool,
    pub sessions: usize,
    pub bytes: u64,
    pub first: Option<DateTime<Utc>>,
    pub last: Option<DateTime<Utc>>,
    /// The folder is one of KAgent's projects.
    pub is_project: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceScan {
    pub source: &'static str,
    pub label: &'static str,
    pub found: bool,
    pub error: Option<String>,
    pub sessions: usize,
    pub bytes: u64,
    pub first: Option<DateTime<Utc>>,
    pub last: Option<DateTime<Utc>>,
    pub projects: Vec<ProjectScan>,
}

fn is_project(env: &Env, folder: &str) -> bool {
    std::fs::canonicalize(folder).is_ok_and(|c| env.projects.contains(&c))
}

fn empty(source: Source, error: Option<String>) -> SourceScan {
    SourceScan { source: source.id(), label: source.label(), found: false, error, sessions: 0, bytes: 0, first: None, last: None, projects: vec![] }
}

pub fn scan_source(env: &Env, source: Source) -> SourceScan {
    if !env.sources.path(source).exists() {
        return empty(source, None);
    }
    match source {
        Source::Claude => {
            let list = match candidates(env, source) {
                Ok(l) => l,
                Err(e) => return empty(source, Some(e)),
            };
            let mut groups: BTreeMap<String, ProjectScan> = BTreeMap::new();
            for c in list.iter().filter(|c| !c.subagent) {
                let g = groups.entry(c.key.clone()).or_insert_with(|| {
                    let folder = c.key.replace('-', "/");
                    ProjectScan { key: c.key.clone(), is_project: is_project(env, &folder), folder, exact: false, sessions: 0, bytes: 0, first: None, last: None }
                });
                g.sessions += 1;
                g.bytes += c.size();
                g.first = Some(g.first.map_or(c.updated, |f| f.min(c.updated)));
                g.last = Some(g.last.map_or(c.updated, |l| l.max(c.updated)));
            }
            let mut projects: Vec<ProjectScan> = groups.into_values().collect();
            projects.sort_by_key(|a| std::cmp::Reverse(a.last));
            SourceScan {
                source: source.id(),
                label: source.label(),
                found: true,
                error: None,
                sessions: projects.iter().map(|p| p.sessions).sum(),
                bytes: projects.iter().map(|p| p.bytes).sum(),
                first: projects.iter().filter_map(|p| p.first).min(),
                last: projects.iter().filter_map(|p| p.last).max(),
                projects,
            }
        }
        Source::Copilot => {
            let list = match candidates(env, source) {
                Ok(l) => l,
                Err(e) => return empty(source, Some(e)),
            };
            let mut groups: BTreeMap<String, ProjectScan> = BTreeMap::new();
            for c in list.iter().filter(|c| c.problem.is_none()) {
                let g = groups.entry(c.key.clone()).or_insert_with(|| ProjectScan { is_project: is_project(env, &c.key), key: c.key.clone(), folder: c.key.clone(), exact: true, sessions: 0, bytes: 0, first: None, last: None });
                g.sessions += 1;
                g.bytes += c.size();
                g.first = Some(g.first.map_or(c.updated, |f| f.min(c.updated)));
                g.last = Some(g.last.map_or(c.updated, |l| l.max(c.updated)));
            }
            let mut projects: Vec<ProjectScan> = groups.into_values().collect();
            projects.sort_by_key(|a| std::cmp::Reverse(a.last));
            SourceScan {
                source: source.id(),
                label: source.label(),
                found: true,
                error: None,
                sessions: projects.iter().map(|p| p.sessions).sum(),
                bytes: projects.iter().map(|p| p.bytes).sum(),
                first: projects.iter().filter_map(|p| p.first).min(),
                last: projects.iter().filter_map(|p| p.last).max(),
                projects,
            }
        }
        Source::Zcode => {
            let run = || -> Result<SourceScan, String> {
                let conn = zcode::open(&env.sources.zcode)?;
                let rows = zcode::by_directory(&conn)?;
                let projects: Vec<ProjectScan> = rows
                    .into_iter()
                    .map(|(dir, n, first, last)| ProjectScan { is_project: is_project(env, &dir), key: dir.clone(), folder: dir, exact: true, sessions: n, bytes: 0, first: first.and_then(zcode::time_ms), last: last.and_then(zcode::time_ms) })
                    .collect();
                Ok(SourceScan {
                    source: source.id(),
                    label: source.label(),
                    found: true,
                    error: None,
                    sessions: projects.iter().map(|p| p.sessions).sum(),
                    // The database holds every session in one file: its size is what there is.
                    bytes: std::fs::metadata(&env.sources.zcode).map_or(0, |m| m.len()),
                    first: projects.iter().filter_map(|p| p.first).min(),
                    last: projects.iter().filter_map(|p| p.last).max(),
                    projects,
                })
            };
            run().unwrap_or_else(|e| SourceScan { found: true, ..empty(source, Some(e)) })
        }
    }
}

pub fn scan(env: &Env) -> Vec<SourceScan> {
    Source::ALL.iter().map(|s| scan_source(env, *s)).collect()
}
