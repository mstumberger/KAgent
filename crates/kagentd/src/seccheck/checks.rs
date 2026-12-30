//! The fixed table of checks (security-checks.md section 6, T-06): code only. A check gets the resolved target and nothing else: no
//! argument of a model, a page or a tool result reaches a command line or an address.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::git;
use super::proof::{self, Fetcher, Look};
use super::settings::Kind;
use crate::net::guard::clean;
use crate::web::guard::Resolver;

/// More files of secret names than this in one run fails it.
const FLAGGED_MAX: usize = 1000;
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
    report.assets.push(NewAsset { kind: "host", value: host.to_string(), raw: None, parent: None, in_scope: true });
    let under = Some(("host", host.to_string()));
    report.assets.extend(look.addresses.iter().map(|a| NewAsset { kind: "address", value: a.to_string(), raw: None, parent: under.clone(), in_scope: false }));
    report.assets.extend(look.redirect.iter().map(|h| NewAsset { kind: "host", value: h.clone(), raw: None, parent: under.clone(), in_scope: false }));
    report.look = Some(look);
    report
}

/// A tracked file whose name says it holds a key or secrets.
pub fn secret_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    [".env", "id_rsa", "id_ed25519", "serviceAccountKey.json"].contains(&name) || [".pem", ".jks", ".p12"].iter().any(|e| lower.ends_with(e))
}

/// The names `git ls-files -z` gives, as bytes. No file is opened.
async fn tracked(dir: &Path) -> Result<Vec<Vec<u8>>, &'static str> {
    let (ok, bytes) = git::output(dir, "ls-files", &["-z"]).await?;
    if bytes.len() as u64 > git::LIST_MAX {
        return Err("the list of tracked files is too long to judge");
    }
    if !ok {
        return Err("git could not list the tracked files");
    }
    let files: Vec<Vec<u8>> = bytes.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect();
    // An index that is gone lists nothing and ends well: nothing seen is not nothing there.
    if files.is_empty() && !nothing_committed(dir).await? {
        return Err("the index is missing or empty");
    }
    Ok(files)
}

/// Whether the repository has no commit, or its last commit holds no file.
async fn nothing_committed(dir: &Path) -> Result<bool, &'static str> {
    let (ok, files) = git::output(dir, "ls-tree", &["-r", "--name-only", "-z", "HEAD"]).await?;
    if ok || !files.is_empty() {
        return Ok(files.is_empty());
    }
    // No commit at all: HEAD names a branch, and there is no ref.
    let (named, _) = git::output(dir, "symbolic-ref", &["-q", "HEAD"]).await?;
    let (listed, refs) = git::output(dir, "for-each-ref", &["--count=1"]).await?;
    Ok(named && listed && refs.is_empty())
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
    let listed = match tracked(dir).await {
        Ok(f) => f,
        Err(why) => return Report::ended(Outcome::Failed(why.into())),
    };
    let files: Vec<(String, &Vec<u8>)> = listed.iter().map(|raw| (String::from_utf8_lossy(raw).into_owned(), raw)).collect();
    let flagged: Vec<&(String, &Vec<u8>)> = files.iter().filter(|(p, _)| secret_name(p)).collect();
    if flagged.len() > FLAGGED_MAX {
        return Report::ended(Outcome::Failed(format!("too many flagged files: {}", flagged.len())));
    }
    let repo = dir.to_string_lossy().to_string();
    let mut report = Report::ended(Outcome::Ran);
    report.note = Some(counted(files.iter().map(|(p, _)| p.as_str())));
    report.assets.push(NewAsset { kind: "repo", value: repo.clone(), raw: None, parent: None, in_scope: true });
    for (path, raw) in flagged {
        let raw = (*raw).clone();
        report.assets.push(NewAsset { kind: "file", value: path.clone(), raw: Some(raw.clone()), parent: Some(("repo", repo.clone())), in_scope: true });
        report.found.push(Found { severity: "medium", title: TITLE, place: path.clone(), raw, caveat: CAVEAT, fix: FIX, evidence: path.clone(), asset: "file" });
    }
    report
}
