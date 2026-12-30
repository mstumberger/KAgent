//! The fixed table of checks (security-checks.md section 6, T-06): code only. A check gets the resolved target and nothing else: no
//! argument of a model, a page or a tool result reaches a command line or an address.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::AsyncReadExt;

use super::proof::{self, Fetcher, Look};
use super::settings::Kind;
use crate::net::guard::clean;
use crate::web::guard::Resolver;

/// The most of `git ls-files` that is read.
const LIST_MAX: u64 = 16 * 1024 * 1024;
const TITLE: &str = "a key or secrets file is tracked in git";
const CAVEAT: &str = "Found by the file name. The file was not opened, so it may hold nothing secret.";
const FIX: &str = "Take it out of git, keep it out with .gitignore, and change the key or password it holds: the history keeps the old one.";

#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub id: &'static str,
    pub kinds: &'static [Kind],
    pub title: &'static str,
    pub version: u32,
}

pub const PROOF: &str = "proof";
pub const INVENTORY: &str = "inventory";

pub const CHECKS: [Check; 2] = [
    Check { id: PROOF, kinds: &[Kind::Site], title: "Verify ownership", version: 1 },
    Check { id: INVENTORY, kinds: &[Kind::Repo], title: "List tracked files", version: 1 },
];

pub fn check(id: &str) -> Option<&'static Check> {
    CHECKS.iter().find(|c| c.id == id)
}

/// A target resolved by the daemon from the owner's list.
#[derive(Debug, Clone)]
pub enum Resolved {
    Repo(PathBuf),
    Site { host: String, token: String },
    /// A kind no check of this version reaches.
    Nothing,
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
    /// The `(kind, value)` it belongs to.
    pub parent: Option<(&'static str, String)>,
    pub in_scope: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub severity: &'static str,
    pub title: &'static str,
    /// The place as found: it makes the id; it is cleaned where it is stored.
    pub place: String,
    pub caveat: &'static str,
    pub fix: &'static str,
    /// Kept as proof.
    pub evidence: String,
    /// The asset the finding names, `(kind, value)`.
    pub asset: (&'static str, String),
}

#[derive(Debug, Clone)]
pub struct Report {
    pub outcome: Outcome,
    /// What the check counted.
    pub note: Option<String>,
    pub found: Vec<Found>,
    pub assets: Vec<NewAsset>,
    /// Of the check `proof`.
    pub look: Option<Look>,
}

impl Report {
    pub fn ended(outcome: Outcome) -> Self {
        Self { outcome, note: None, found: Vec::new(), assets: Vec::new(), look: None }
    }
}

pub struct Tools {
    pub resolver: Arc<dyn Resolver>,
    pub fetcher: Arc<dyn Fetcher>,
}

pub async fn run(check: &Check, target: &Resolved, tools: &Tools) -> Report {
    match (check.id, target) {
        (PROOF, Resolved::Site { host, token }) => prove(host, token, tools).await,
        (INVENTORY, Resolved::Repo(dir)) => inventory(dir).await,
        // Fail closed (T-16).
        _ => Report::ended(Outcome::Failed("this check does not run on this target".into())),
    }
}

async fn prove(host: &str, token: &str, tools: &Tools) -> Report {
    let look = proof::look(tools.resolver.clone(), tools.fetcher.as_ref(), host, token).await;
    let mut report = Report::ended(look.problem.clone().map_or(Outcome::Ran, Outcome::Failed));
    report.assets.push(NewAsset { kind: "host", value: host.to_string(), parent: None, in_scope: true });
    let under = Some(("host", host.to_string()));
    report.assets.extend(look.addresses.iter().map(|a| NewAsset { kind: "address", value: a.to_string(), parent: under.clone(), in_scope: false }));
    report.assets.extend(look.redirect.iter().map(|h| NewAsset { kind: "host", value: h.clone(), parent: under.clone(), in_scope: false }));
    report.look = Some(look);
    report
}

/// A tracked file whose name says it holds a key or secrets.
pub fn secret_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    [".env", "id_rsa", "id_ed25519", "serviceAccountKey.json"].contains(&name) || [".pem", ".jks", ".p12"].iter().any(|e| lower.ends_with(e))
}

/// `git ls-files -z` through KAgent's hardened git. No file is opened.
async fn tracked(dir: &Path) -> Result<Vec<String>, &'static str> {
    const FAILED: &str = "git could not list the tracked files";
    let command = kagent_core::gitsafe::command(dir, "ls-files", &["-z"]).map_err(|_| "its .git is not one KAgent runs git in")?;
    let mut command = tokio::process::Command::from(command);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| "git could not be started")?;
    let mut bytes = Vec::new();
    child.stdout.take().ok_or(FAILED)?.take(LIST_MAX + 1).read_to_end(&mut bytes).await.map_err(|_| FAILED)?;
    if bytes.len() as u64 > LIST_MAX {
        return Err("the list of tracked files is too long to judge");
    }
    if !child.wait().await.map_err(|_| FAILED)?.success() {
        return Err(FAILED);
    }
    Ok(bytes.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect())
}

/// "3 tracked files: rs 2, (none) 1": the ten most frequent extensions.
fn counted(files: &[String]) -> String {
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for f in files {
        let ext = Path::new(f).extension().and_then(|e| e.to_str()).map(|e| clean::line(&e.to_ascii_lowercase(), 12)).filter(|e| !e.is_empty()).unwrap_or_else(|| "(none)".into());
        *by.entry(ext).or_default() += 1;
    }
    let mut by: Vec<(String, usize)> = by.into_iter().collect();
    by.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = by.iter().take(10).map(|(e, n)| format!("{e} {n}")).collect();
    let rest: usize = by.iter().skip(10).map(|(_, n)| n).sum();
    let more = if rest == 0 { String::new() } else { format!(", other {rest}") };
    format!("{} tracked files: {}{more}", files.len(), top.join(", "))
}

async fn inventory(dir: &Path) -> Report {
    let files = match tracked(dir).await {
        Ok(f) => f,
        Err(why) => return Report::ended(Outcome::Failed(why.into())),
    };
    let repo = dir.to_string_lossy().to_string();
    let mut report = Report::ended(Outcome::Ran);
    report.note = Some(counted(&files));
    report.assets.push(NewAsset { kind: "repo", value: repo.clone(), parent: None, in_scope: true });
    for path in files.iter().filter(|p| secret_name(p)) {
        report.assets.push(NewAsset { kind: "file", value: path.clone(), parent: Some(("repo", repo.clone())), in_scope: true });
        report.found.push(Found { severity: "medium", title: TITLE, place: path.clone(), caveat: CAVEAT, fix: FIX, evidence: path.clone(), asset: ("file", path.clone()) });
    }
    report
}
