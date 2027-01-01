//! The fixed table of checks (security-checks.md section 6, T-06): code only. A check gets the resolved target and nothing else: no
//! argument of a model, a page or a tool result reaches a command line or an address.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::server_judged::NOT_CHECKED;
use super::code::CodeEnv;
use super::code_files;
use super::code_history;
use super::code_tree;
use super::deep_run::{DEEP_AUDIT, DEEP_RETEST};
use super::git::Runner;
use super::proof::{self, Fetcher, Look};
use super::server_check;
use super::server_ssh::{Gone, Ssh};
use super::settings::Kind;
use crate::net::guard::clean;
use crate::web::guard::Resolver;

/// More findings than this in one run fails it.
pub const FINDINGS_MAX: usize = 1000;

#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub id: &'static str,
    pub kinds: &'static [Kind],
    pub title: &'static str,
    pub version: u32,
}

pub const PROOF: &str = "proof";
pub const INVENTORY: &str = "inventory";
pub const SECRETS: &str = "secrets";
pub const HISTORY: &str = "secrets-history";
pub const FILES: &str = "files";

/// The checks of a site (section 17); `site::run` runs them.
pub const TLS: &str = "tls";
pub const HEADERS: &str = "headers";
pub const PUBLIC_FILES: &str = "public-files";

pub const SERVER_LISTEN: &str = "server-listen";
pub const SERVER_SSH: &str = "server-ssh";

pub const SERVER_UPDATES: &str = "server-updates";
pub const SERVER_SERVICES: &str = "server-services";

pub const SERVER_FILES: &str = "server-files";
pub const SERVER_LOGS: &str = "server-logs";

pub const CHECKS: [Check; 14] = [
    Check { id: PROOF, kinds: &[Kind::Site, Kind::Server], title: "Verify ownership", version: 1 },
    Check { id: INVENTORY, kinds: &[Kind::Repo], title: "List tracked files", version: 1 },
    Check { id: SECRETS, kinds: &[Kind::Repo], title: "Leaked secrets in the files", version: 1 },
    Check { id: HISTORY, kinds: &[Kind::Repo], title: "Leaked secrets in the history", version: 1 },
    Check { id: FILES, kinds: &[Kind::Repo], title: "Unsafe files and settings", version: 1 },
    Check { id: TLS, kinds: &[Kind::Site], title: "Certificate and TLS", version: 1 },
    Check { id: HEADERS, kinds: &[Kind::Site], title: "Security headers, cookies and redirects", version: 1 },
    Check { id: PUBLIC_FILES, kinds: &[Kind::Site], title: "Files that must not be public", version: 1 },
    Check { id: SERVER_LISTEN, kinds: &[Kind::Server], title: "What listens on the server", version: 1 },
    Check { id: SERVER_SSH, kinds: &[Kind::Server], title: "How ssh is set on the server", version: 1 },
    Check { id: SERVER_UPDATES, kinds: &[Kind::Server], title: "Pending updates", version: 1 },
    Check { id: SERVER_SERVICES, kinds: &[Kind::Server], title: "Services, firewall and containers", version: 1 },
    Check { id: SERVER_FILES, kinds: &[Kind::Server], title: "Secret files and disk", version: 1 },
    Check { id: SERVER_LOGS, kinds: &[Kind::Server], title: "Do the logs reach back", version: 1 },
];

pub fn check(id: &str) -> Option<&'static Check> {
    CHECKS.iter().find(|c| c.id == id)
}

/// The title of a check, also of the deep audit, which is not in the table: a run of the table cannot start it.
pub fn title(id: &str) -> &str {
    [&DEEP_AUDIT, &DEEP_RETEST].into_iter().chain(&CHECKS).find(|c| c.id == id).map_or(id, |c| c.title)
}

/// A target resolved by the daemon from the owner's list.
#[derive(Debug, Clone)]
pub enum Resolved {
    Repo(PathBuf),
    Site { host: String, token: String },
    Server { alias: String, token: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ran,
    Skipped(String),
    Failed(String),
}

impl Outcome {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Skipped(_) => "skipped",
            Self::Failed(_) => "failed",
        }
    }

    pub fn why(&self) -> Option<&str> {
        match self {
            Self::Ran => None,
            Self::Skipped(w) | Self::Failed(w) => Some(w),
        }
    }
}

/// Something computed by code to remember: never a target by itself (T-14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAsset {
    pub kind: &'static str,
    pub value: String,
    /// The bytes that tell it apart, when `value` is only how it is shown.
    pub raw: Option<Vec<u8>>,
    /// The `(kind, value)` it belongs to.
    pub parent: Option<(&'static str, String)>,
    pub in_scope: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub severity: &'static str,
    pub title: &'static str,
    /// The place as shown; it is cleaned where it is stored.
    pub place: String,
    /// The bytes of the place: they make the id, so two names that show alike stay two.
    pub raw: Vec<u8>,
    pub caveat: &'static str,
    pub fix: &'static str,
    /// Kept as proof.
    pub evidence: String,
    /// The kind of the asset the finding names; its bytes are `raw`.
    pub asset: &'static str,
}

/// What a check did not read this time though it is there: what it said of it before is neither seen nor gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// Every finding of the file with this path.
    File(Vec<u8>),
    /// The one finding with these `raw` bytes.
    Finding(Vec<u8>),
    /// Every finding that names the asset of this kind and these bytes.
    Asset(&'static str, Vec<u8>),
}

/// What is kept beside a review finding (section 21.5): the claim a model wrote, and what a retest looks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    /// The `raw` of its finding.
    pub raw: Vec<u8>,
    pub claim: String,
    pub lines: usize,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub outcome: Outcome,
    /// What the check counted.
    pub note: Option<String>,
    pub found: Vec<Found>,
    pub assets: Vec<NewAsset>,
    pub unread: Vec<Unread>,
    /// What identifies the findings of places this run could not look at: they stay as they are.
    pub unjudged: Vec<Vec<u8>>,
    /// Of a deep audit.
    pub reviews: Vec<Review>,
    /// The `raw` of the findings a retest saw to be gone; of a deep audit nothing else makes one `fixed`.
    pub closed: Vec<Vec<u8>>,
    /// Of the check `proof`.
    pub look: Option<Look>,
}

impl Report {
    /// Whether the run did not look at everything it is for: a place it could not read or judge, or a part its note counts as left out.
    pub fn partial(&self) -> bool {
        let left = |part: &str| part.starts_with(NOT_CHECKED) || part.starts_with("partial: ") || ["not read", "lines cut", "not judged"].iter().any(|w| part.contains(w));
        !self.unread.is_empty() || !self.unjudged.is_empty() || self.note.as_deref().is_some_and(|n| n.split("; ").any(left))
    }

    pub fn ended(outcome: Outcome) -> Self {
        Self { outcome, note: None, found: Vec::new(), assets: Vec::new(), unread: Vec::new(), unjudged: Vec::new(), reviews: Vec::new(), closed: Vec::new(), look: None }
    }
}

pub struct Tools {
    pub resolver: Arc<dyn Resolver>,
    pub fetcher: Arc<dyn Fetcher>,
    pub code: CodeEnv,
    pub ssh: Ssh,
    pub now: i64,
}

pub async fn run(check: &Check, target: &Resolved, tools: &Tools) -> Report {
    match (check.id, target) {
        (PROOF, Resolved::Site { host, token }) => prove(host, token, tools).await,
        (PROOF, Resolved::Server { alias, token }) => prove_server(alias, token, tools).await,
        (id, Resolved::Server { alias, .. }) => server_check::check(id, alias, &tools.ssh, tools.now).await,
        (INVENTORY, Resolved::Repo(dir)) => inventory(dir).await,
        (SECRETS, Resolved::Repo(dir)) => code_tree::secrets(dir, &tools.code).await,
        (HISTORY, Resolved::Repo(dir)) => code_history::history(dir, &tools.code).await,
        (FILES, Resolved::Repo(dir)) => code_files::files(dir, &tools.code).await,
        // Fail closed (T-16).
        _ => Report::ended(Outcome::Failed("this check does not run on this target".into())),
    }
}

async fn prove(host: &str, token: &str, tools: &Tools) -> Report {
    let look = proof::look(tools.resolver.clone(), tools.fetcher.as_ref(), host, token).await;
    let mut report = Report::ended(look.problem.clone().map_or(Outcome::Ran, Outcome::Failed));
    report.assets.push(NewAsset { kind: "host", value: host.to_string(), raw: None, parent: None, in_scope: true });
    let under = Some(("host", host.to_string()));
    report.assets.extend(look.addresses.iter().map(|a| NewAsset { kind: "address", value: a.to_string(), raw: None, parent: under.clone(), in_scope: false }));
    report.assets.extend(look.redirect.iter().map(|h| NewAsset { kind: "host", value: h.clone(), raw: None, parent: under.clone(), in_scope: false }));
    report.look = Some(look);
    report
}

async fn prove_server(alias: &str, token: &str, tools: &Tools) -> Report {
    let problem = server_check::prove(&tools.ssh, alias, token).await.err();
    let outcome = match problem {
        None => Outcome::Ran,
        Some(Gone::NotInstalled) => Outcome::Skipped(Gone::NotInstalled.why().into()),
        Some(gone) => Outcome::Failed(gone.why().into()),
    };
    let mut report = Report::ended(outcome);
    report.assets.push(NewAsset { kind: "server", value: alias.to_string(), raw: None, parent: None, in_scope: true });
    report.look = Some(Look { problem: problem.map(|g| g.why().to_string()), ..Default::default() });
    report
}

/// "3 tracked files: rs 2, (none) 1": the ten most frequent extensions.
fn counted<'a>(files: impl Iterator<Item = &'a str>) -> String {
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0usize;
    for f in files {
        total += 1;
        let ext = Path::new(f).extension().and_then(|e| e.to_str()).map(|e| clean::line(&e.to_ascii_lowercase(), 12)).filter(|e| !e.is_empty()).unwrap_or_else(|| "(none)".into());
        *by.entry(ext).or_default() += 1;
    }
    let mut by: Vec<(String, usize)> = by.into_iter().collect();
    by.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = by.iter().take(10).map(|(e, n)| format!("{e} {n}")).collect();
    let rest: usize = by.iter().skip(10).map(|(_, n)| n).sum();
    let more = if rest == 0 { String::new() } else { format!(", other {rest}") };
    format!("{total} tracked files: {}{more}", top.join(", "))
}

async fn inventory(dir: &Path) -> Report {
    let listed = match Runner::Plain.tracked(dir).await {
        Ok(f) => f,
        Err(why) => return Report::ended(Outcome::Failed(why.into())),
    };
    let files: Vec<String> = listed.iter().map(|raw| String::from_utf8_lossy(raw).into_owned()).collect();
    let mut report = Report::ended(Outcome::Ran);
    report.note = Some(counted(files.iter().map(String::as_str)));
    report.assets.push(NewAsset { kind: "repo", value: dir.to_string_lossy().to_string(), raw: None, parent: None, in_scope: true });
    report
}
