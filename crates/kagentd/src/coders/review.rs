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
    let read = tokio::task::spawn_blocking(move || {
        if let Some(t) = tree.as_ref() {
            if let Err(e) = coder_tree::commit_end(t) {
                tracing::warn!("the end commit of a coder run in {} failed: {e}", t.path);
            }
        }
        coder_tree::review(&folder, &project, tree.as_ref())
    })
    .await
    .ok()?;
    let review = CoderReview { tool: coder.tool.id().to_string(), profile: coder.profile.clone(), edited, ..read };
    agent.coder_review(id, review.clone()).await;
    Some(review)
}

/// A name for the report: quoted, its quotes and backticks made plain, so it cannot close the quote it stands in.
fn quoted(name: &str) -> String {
    format!("\"{}\"", coder_tree::data_line(name, 200).replace(['"', '`'], "'"))
}

/// The lines after the third line of the report (coders.md section 8.3); none for a folder that is no git repository.
pub fn report_lines(r: &CoderReview) -> String {
    if r.diff.is_none() {
        return String::new();
    }
    let (added, removed) = r.changed.iter().fold((0u64, 0u64), |(a, d), c| (a + u64::from(c.added.unwrap_or(0)), d + u64::from(c.removed.unwrap_or(0))));
    let mut out = match (&r.branch, &r.base) {
        (Some(branch), Some(base)) => format!("review: branch {branch} from {}, {} commit{}, {} file{} changed (+{added} -{removed})", base.chars().take(12).collect::<String>(), r.commit_count, if r.commit_count == 1 { "" } else { "s" }, r.changed_count, if r.changed_count == 1 { "" } else { "s" }),
        _ => format!("review: in the project folder (no worktree), {} file{} changed against HEAD (+{added} -{removed})", r.changed_count, if r.changed_count == 1 { "" } else { "s" }),
    };
    if !r.changed.is_empty() {
        let names: Vec<String> = r.changed.iter().take(REPORT_FILES).map(|c| match (c.added, c.removed) {
            (Some(a), Some(d)) => format!("{} +{a} -{d}", quoted(&c.path)),
            _ => format!("{} binary", quoted(&c.path)),
        }).collect();
        let more = r.changed.len().saturating_sub(REPORT_FILES);
        out.push_str(&format!("\nfiles (names from git, data): {}{}", names.join(", "), if more > 0 { format!(", and {more} more") } else { String::new() }));
    }
    if r.dirty_project {
        out.push_str("\nthe project had uncommitted changes: the run started without them");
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
