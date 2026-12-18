//! The end of a coder run (coders.md section 8.3): KAgent's commit in the run's own worktree, the review on `coder.review`, the lines
//! the report to the parent carries, and `GET /api/coders/:id/review`. Names and subjects are the run's data: quoted, one line, cut.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::Agent;
use kagent_core::workflow::coder_tree::{self, CoderReview};

use crate::server::{not_found, ApiResult};
use crate::AppState;

/// How many edited files the review keeps from the stream, and how many changed files the report names.
const MAX_EDITED: usize = 100;
const REPORT_FILES: usize = 20;
const NAME_CHARS: usize = 100;

/// Commit what the run left in its worktree, read the review and record it on the run's session. None for a run with no project
/// (research) or no coder meta.
pub async fn at_end(agent: &Arc<Agent>, id: &str, parent: &str) -> Option<CoderReview> {
    let meta = agent.store().meta(id).await.ok()?;
    let coder = meta.coder?;
    let folder = meta.project?;
    let edited: Vec<String> = agent
        .child_of(parent, id)
        .map(|(view, _, _)| view.files.iter().filter(|f| f.changed).map(|f| coder_tree::data_line(&f.path, 300)).take(MAX_EDITED).collect())
        .unwrap_or_default();
    let tree = coder.tree();
    let project = coder.project.clone();
    let mut read = tokio::task::spawn_blocking(move || read_tree(&folder, &project, tree.as_ref(), true)).await.ok()?;
    if let Some(why) = coder.no_worktree.as_deref() {
        read.notes.insert(0, format!("no worktree: {why}"));
    }
    let review = CoderReview { tool: coder.tool.id().to_string(), profile: coder.profile.clone(), edited, ..read };
    agent.coder_review(id, review.clone()).await;
    Some(review)
}

/// The end commit and the review of a run's tree (blocking: git and a walk of the folder). A worktree the run left nothing in is
/// removed with its branch when `remove_empty` says so; a kept one has its size measured (coders.md section 8.2). Also the restart's
/// way (`recovery.rs`), which removes nothing.
pub fn read_tree(folder: &str, project: &str, tree: Option<&coder_tree::CoderTree>, remove_empty: bool) -> CoderReview {
    let mut committed = None;
    if let Some(t) = tree {
        match coder_tree::commit_end(t) {
            Ok(c) => committed = c,
            Err(e) => tracing::warn!("the end commit of a coder run in {} failed: {e}", t.path),
        }
    }
    let mut r = coder_tree::review(folder, project, tree);
    let Some(t) = tree else { return r };
    if t.lfs {
        r.notes.push("files of Git LFS are pointers in this worktree (not downloaded)".into());
    }
    if remove_empty && committed.is_none() && r.commit_count == 0 && r.changed_count == 0 && coder_tree::drop_if_empty(project, t).unwrap_or(false) {
        r.removed = true;
        r.diff = None;
        r.status.clear();
        return r;
    }
    r.worktree_bytes = coder_tree::folder_bytes(std::path::Path::new(&t.path), 200_000, std::time::Duration::from_secs(2));
    r.notes.push(match r.worktree_bytes {
        Some(b) => format!("the worktree stays with everything in it, build output too ({}): KAgent does not remove it", size_words(b)),
        None => "the worktree stays with everything in it, build output too (its size was not measured: too many files): KAgent does not remove it".into(),
    });
    r
}

/// A size in KAgent's words.
fn size_words(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

/// After a restart (coders.md section 8.5): the end commit and the review of a run a gone daemon left in its worktree, recorded on
/// the run; the lines for the parent's message, or none for a run without a worktree.
pub async fn after_restart(agent: &Arc<Agent>, id: &str) -> Option<String> {
    let meta = agent.store().meta(id).await.ok()?;
    let coder = meta.coder?;
    let tree = coder.tree()?;
    let (folder, project, t) = (tree.path.clone(), coder.project.clone(), tree.clone());
    let read = tokio::task::spawn_blocking(move || read_tree(&folder, &project, Some(&t), false)).await.ok();
    let mut lines = format!("its work stays on branch {} in {}", tree.branch, tree.path);
    if let Some(read) = read {
        let review = CoderReview { tool: coder.tool.id().to_string(), profile: coder.profile.clone(), ..read };
        let more = report_lines(&review);
        agent.coder_review(id, review).await;
        if !more.is_empty() {
            lines = format!("{lines}\n{more}");
        }
    }
    Some(lines)
}

/// A name for the report: quoted, its quotes and backticks made plain, so it cannot close the quote it stands in, cut to about 100
/// characters (the parent's model reads it).
fn quoted(name: &str) -> String {
    format!("\"{}\"", coder_tree::data_line(name, NAME_CHARS).replace(['"', '`'], "'"))
}

/// The lines after the third line of the report (coders.md section 8.3); none for a folder that is no git repository.
pub fn report_lines(r: &CoderReview) -> String {
    if r.removed {
        return format!("review: the run left no change: its worktree and its branch {} were removed", r.branch.as_deref().unwrap_or(""));
    }
    if r.diff.is_none() {
        return r.notes.join("\n");
    }
    let (added, removed) = (r.lines_added, r.lines_removed);
    let mut out = match (&r.branch, &r.base) {
        (Some(branch), Some(base)) => format!("review: branch {branch} from {}, {} commit{}, {} file{} changed (+{added} -{removed})", base.chars().take(12).collect::<String>(), r.commit_count, if r.commit_count == 1 { "" } else { "s" }, r.changed_count, if r.changed_count == 1 { "" } else { "s" }),
        _ => format!("review: in the project folder (no worktree), {} file{} changed against HEAD (+{added} -{removed})", r.changed_count, if r.changed_count == 1 { "" } else { "s" }),
    };
    if !r.changed.is_empty() {
        let names: Vec<String> = r.changed.iter().take(REPORT_FILES).map(|c| match (c.added, c.removed) {
            (Some(a), Some(d)) => format!("{} +{a} -{d}", quoted(&c.path)),
            _ => format!("{} binary", quoted(&c.path)),
        }).collect();
        // The run's names are data: on a line marked `| ` as a worker's lines (workflows.md section 13.8). The rest is counted.
        let more = (r.changed_count as usize).saturating_sub(names.len());
        out.push_str(&format!("\n| files (names from git, data): {}{}", names.join(", "), if more > 0 { format!(", and {more} more") } else { String::new() }));
    }
    if r.dirty_project {
        out.push_str("\nthe project had uncommitted changes: the run started without them");
    }
    for note in &r.notes {
        out.push_str(&format!("\n{note}"));
    }
    if r.branch.is_some() {
        out.push_str("\nNothing was merged or pushed: taking it over is the owner's decision.");
    }
    out
}

/// The review of session `id`: none for a session that is not a coder run or a run that has not ended.
pub async fn review_of(agent: &Agent, id: &str) -> Option<CoderReview> {
    agent.store().meta(id).await.ok().and_then(|m| m.coder).and_then(|c| c.review)
}

/// GET `/api/coders/:id/review`: the review of an ended coder run; 404 for another session or a run that has none yet.
pub async fn route(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    match review_of(&st.agent, &id).await {
        Some(r) => Ok(Json(r).into_response()),
        None => Err(not_found(format!("no review for '{id}': not a coder run, or it has not ended"))),
    }
}
