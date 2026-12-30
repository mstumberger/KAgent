//! Deep research (docs/specs/research.md, security work): a question answered from several web pages, with quotes the code checked.
//!
//! The program runs the steps; a model plans, reads one page at a time and writes, and never has a tool while it does. Nothing here knows the
//! network: the pages come through `Web`, which the daemon builds on the guarded fetch and search of `web.md`.

pub mod ask;
mod limits;
pub mod quote;
pub mod report;
mod shapes;
pub mod sites;
mod steps;

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub use limits::{Depth, Limits, Why};
pub use steps::{run, write_found};

use crate::agent::spend::Spend;
use crate::model::ModelClient;
use report::{Gathered, Report};
use sites::SiteRules;

/// One result of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub url: String,
}

/// A page as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Where it was in the end, after redirects.
    pub url: String,
    pub title: String,
    pub text: String,
}

/// The web as a research sees it. An error is a short sentence for the report, never the page's words.
#[async_trait]
pub trait Web: Send + Sync {
    async fn search(&self, query: &str) -> Result<Vec<Found>, String>;
    /// Reads one page. `rules` hold for the address and for every redirect on the way.
    async fn page(&self, url: &str, rules: &SiteRules) -> Result<Page, String>;
}

/// The models of a research.
#[derive(Debug, Clone)]
pub struct Models {
    /// Plans, looks for gaps and writes the report.
    pub main: String,
    /// Reads the pages.
    pub reader: String,
    /// Requests to the reader at one time: 1 for a model on this machine.
    pub at_once: usize,
    /// Characters of a page the reader's window holds.
    pub page_chars: usize,
    /// A model that thinks gets no output limit: it would cut the answer off.
    pub main_thinks: bool,
    pub reader_thinks: bool,
}

/// What the owner agreed to.
#[derive(Debug, Clone)]
pub struct Job {
    pub question: String,
    pub depth: Depth,
    pub sites: SiteRules,
    /// Micro-units of the spend guard's currency; none: the depth's own.
    pub max_cost: Option<i64>,
    /// The top-level conversation its requests are counted against.
    pub conversation: String,
}

/// What a research works with.
#[derive(Clone)]
pub struct Tools {
    pub model: Arc<dyn ModelClient>,
    pub web: Arc<dyn Web>,
    /// Prices, caps and the ledger; none: no guard (as in the loop).
    pub spend: Option<Arc<dyn Spend>>,
    /// Takes secrets out of a text (the daemon's redactor).
    pub redact: Arc<dyn Fn(&str) -> String + Send + Sync>,
    /// Told after every change.
    pub progress: Arc<dyn Fn(&Progress) + Send + Sync>,
    /// Told what was found so far, after every page: the caller keeps it.
    pub found: Arc<dyn Fn(&Gathered) + Send + Sync>,
}

/// Stop has two steps: `gather` ends the search and writes the report from what there is, `all` ends everything.
#[derive(Debug, Clone, Default)]
pub struct Stops {
    pub gather: CancellationToken,
    pub all: CancellationToken,
}

/// Where a research stands (research.md section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    Done,
    /// Ended by a limit or Stop, with a report.
    Partial,
    Failed,
    /// The daemon stopped while it ran.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    #[default]
    Plan,
    Search,
    Read,
    Write,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub searches: usize,
    pub pages_read: usize,
    pub claims: usize,
    pub micro: i64,
}

/// How a research ended.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// None only after `Stops::all`.
    pub report: Option<Report>,
    /// A limit or Stop ended it early.
    pub ended_by: Option<Why>,
    pub progress: Progress,
}

#[cfg(test)]
mod tests;
