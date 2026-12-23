//! The three answers of a poll, parsed strictly (pr-readiness.md section 6): everything `gh` prints is a stranger's data. An enum
//! value not in the fixed list is `Unexpected` (never ready, never a panic); a missing field refuses that reading; names are cleaned
//! and cut; nothing read here ever goes into a later command. Unknown fields are ignored: GitHub adds fields.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use kagent_core::workflow::worktree::clean_line;

/// Check and workflow names are cut to this, and at most `MAX_NAMES` kept.
pub const NAME_MAX: usize = 80;
pub const MAX_NAMES: usize = 10;
pub const BRANCH_SHOWN_MAX: usize = 120;

/// An enum value KAgent does not know: kept for the owner's page only when it looks like one (`^[A-Z_]{1,40}$`).
pub fn kept_raw(raw: &str) -> String {
    let plain = (1..=40).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_uppercase() || b == b'_');
    if plain {
        raw.to_string()
    } else {
        "?".to_string()
    }
}

macro_rules! fixed_enum {
    ($name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", tag = "is", content = "raw")]
        pub enum $name { $($variant,)* Unexpected(String) }
        impl $name {
            pub fn from_text(s: &str) -> $name {
                match s { $($text => $name::$variant,)* other => $name::Unexpected(kept_raw(other)) }
            }
        }
    };
}

fixed_enum!(PrState { Open = "OPEN", Closed = "CLOSED", Merged = "MERGED" });
fixed_enum!(Mergeability { Mergeable = "MERGEABLE", Conflicting = "CONFLICTING", Unknown = "UNKNOWN" });
fixed_enum!(MergeState {
    Behind = "BEHIND", Blocked = "BLOCKED", Clean = "CLEAN", Dirty = "DIRTY", Draft = "DRAFT", HasHooks = "HAS_HOOKS", Unknown = "UNKNOWN", Unstable = "UNSTABLE",
});
fixed_enum!(ReviewDecision { Approved = "APPROVED", ChangesRequested = "CHANGES_REQUESTED", ReviewRequired = "REVIEW_REQUIRED" });
fixed_enum!(Bucket { Pass = "pass", Fail = "fail", Pending = "pending", Skipping = "skipping", Cancel = "cancel" });

/// A field that must be present but may be null: missing refuses the reading, null is `None`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawView {
    number: u64,
    state: String,
    is_draft: bool,
    is_cross_repository: bool,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    mergeable: String,
    merge_state_status: String,
    #[serde(deserialize_with = "present")]
    review_decision: Option<String>,
    #[serde(deserialize_with = "present")]
    auto_merge_request: Option<serde_json::Value>,
}

/// `gh pr view --json <VIEW_FIELDS>`, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub number: u64,
    pub state: PrState,
    pub is_draft: bool,
    pub is_cross_repository: bool,
    /// Compared byte for byte with KAgent's own branch, never shown to a model; `head_shown` is for the page.
    head_ref_name: String,
    /// 40 or 64 lowercase hex characters.
    pub head: String,
    /// Cleaned and cut, for the page.
    pub base_shown: String,
    pub mergeable: Mergeability,
    pub merge_state: MergeState,
    /// `None`: null (or empty), which the docs do not explain (UNVERIFIED: no review rule applies).
    pub review_decision: Option<ReviewDecision>,
    pub auto_merge: bool,
}

pub fn is_sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl View {
    /// Whether the answer is for the asked number, from this repository (not a fork) and for KAgent's own branch.
    pub fn belongs(&self, asked: u64, branch: &str) -> bool {
        self.number == asked && !self.is_cross_repository && self.head_ref_name.as_bytes() == branch.as_bytes()
    }

    pub fn head_shown(&self) -> String {
        clean_line(&self.head_ref_name, BRANCH_SHOWN_MAX)
    }
}

pub fn parse_view(stdout: &str) -> Result<View, String> {
    let r: RawView = serde_json::from_str(stdout).map_err(|_| "the pull request's answer could not be read".to_string())?;
    if !is_sha(&r.head_ref_oid) {
        return Err("the pull request's head is not a commit id".into());
    }
    Ok(View {
        number: r.number,
        state: PrState::from_text(&r.state),
        is_draft: r.is_draft,
        is_cross_repository: r.is_cross_repository,
        head_ref_name: r.head_ref_name,
        head: r.head_ref_oid,
        base_shown: clean_line(&r.base_ref_name, BRANCH_SHOWN_MAX),
        mergeable: Mergeability::from_text(&r.mergeable),
        merge_state: MergeState::from_text(&r.merge_state_status),
        review_decision: r.review_decision.filter(|d| !d.is_empty()).map(|d| ReviewDecision::from_text(&d)),
        auto_merge: r.auto_merge_request.is_some_and(|v| !v.is_null()),
    })
}

#[derive(Deserialize)]
struct RawCheck {
    name: String,
    state: String,
    bucket: String,
    workflow: String,
}

/// One row of `gh pr checks --required --json <CHECK_FIELDS>`, names cleaned and cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub name: String,
    pub workflow: String,
    /// `state` is kept only when it looks like an enum value.
    pub state: String,
    pub bucket: Bucket,
}

/// A JSON array of rows, each with all four fields; `[]` is "no required checks". Anything else refuses the reading.
pub fn parse_checks(stdout: &str) -> Result<Vec<CheckRow>, String> {
    let rows: Vec<RawCheck> = serde_json::from_str(stdout).map_err(|_| "the required checks could not be read".to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| CheckRow { name: clean_line(&r.name, NAME_MAX), workflow: clean_line(&r.workflow, NAME_MAX), state: kept_raw(&r.state), bucket: Bucket::from_text(&r.bucket) })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawThreads {
    data: RawData,
    #[serde(default)]
    errors: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawData {
    repository: Option<RawRepo>,
    #[serde(default)]
    rate_limit: Option<RawRate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepo {
    pull_request: Option<RawPull>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPull {
    review_threads: RawConn,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawConn {
    page_info: RawPage,
    nodes: Vec<RawNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPage {
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNode {
    is_resolved: bool,
    is_outdated: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRate {
    remaining: i64,
    reset_at: Option<String>,
}

/// The review threads of the GraphQL answer (at most 100: no cursor is ever sent back) and the rate limit it reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Threads {
    /// Not resolved, outdated ones included (how `isOutdated` relates to `isResolved` is not documented).
    pub open: usize,
    pub open_outdated: usize,
    /// `hasNextPage`: more than 100 threads, not all read.
    pub more: bool,
    pub rate: Option<RateLimit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimit {
    pub remaining: i64,
    /// `None` when absent or not a time (its format is UNVERIFIED).
    pub reset_at: Option<DateTime<Utc>>,
}

pub fn parse_threads(stdout: &str) -> Result<Threads, String> {
    let unreadable = || "the review threads could not be read".to_string();
    let r: RawThreads = serde_json::from_str(stdout).map_err(|_| unreadable())?;
    if r.errors.as_ref().is_some_and(|e| !e.is_null()) {
        return Err("GitHub answered the review threads with errors".into());
    }
    let pull = r.data.repository.and_then(|x| x.pull_request).ok_or_else(unreadable)?;
    let nodes = pull.review_threads.nodes;
    Ok(Threads {
        open: nodes.iter().filter(|n| !n.is_resolved).count(),
        open_outdated: nodes.iter().filter(|n| !n.is_resolved && n.is_outdated).count(),
        more: pull.review_threads.page_info.has_next_page,
        rate: r.data.rate_limit.map(|x| RateLimit {
            remaining: x.remaining,
            reset_at: x.reset_at.and_then(|t| DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.with_timezone(&Utc)),
        }),
    })
}
