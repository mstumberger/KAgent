//! `selftest` (security-checks.md section 10): each check against fixtures built in a temporary folder, one that must be found and one
//! that must not. No registered target is touched and nothing leaves the machine.

use std::net::SocketAddr;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::Url;

use super::checks::{self, Outcome, Resolved, Tools};
use super::code::{CodeEnv, Limits, SandboxProbe};
use super::code_patterns;
use super::proof::{Answer, Fetcher};
use super::server_check;
use super::server_rows;
use super::server_ssh::Ssh;
use crate::web::guard::Resolver;

/// A name that resolves to one address and a site that answers one line.
struct Fixture {
    address: &'static str,
    body: &'static str,
}

#[async_trait]
impl Resolver for Fixture {
    async fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::new(self.address.parse().map_err(std::io::Error::other)?, port)])
    }
}

#[async_trait]
impl Fetcher for Fixture {
    async fn get(&self, _url: &Url, _pinned: &[SocketAddr]) -> Result<Answer, String> {
        Ok(Answer { status: 200, body: self.body.as_bytes().to_vec(), ..Default::default() })
    }
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("kagent-sc-{}", uuid::Uuid::new_v4().simple()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A repository that tracks `files`, each with its content.
fn repository(dir: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, content) in files {
        std::fs::write(dir.join(name), content).map_err(|e| e.to_string())?;
    }
    let names = files.iter().map(|f| f.0).collect();
    git(dir, "init", &["-q"])?;
    git(dir, "add", &[vec!["-f", "--"], names].concat())
}

pub(super) fn line(check: &str, positive: bool, negative: bool) -> String {
    let word = |ok: bool| if ok { "ok" } else { "FAILED" };
    format!("{check}: positive {}, negative {}", word(positive), word(negative))
}

async fn inventory(tools: &Tools) -> Result<String, String> {
    let temp = Temp::new().map_err(|e| e.to_string())?;
    let (with, without) = (temp.0.join("with"), temp.0.join("without"));
    repository(&with, &[(".env", "fixture\n"), ("notes.txt", "fixture\n")])?;
    repository(&without, &[("notes.txt", "fixture\n")])?;
    let check = checks::check(checks::INVENTORY).ok_or("no such check")?;
    let two = checks::run(check, &Resolved::Repo(with), tools).await;
    let one = checks::run(check, &Resolved::Repo(without), tools).await;
    let counted = |r: &checks::Report, start: &str| r.outcome == Outcome::Ran && r.found.is_empty() && r.note.as_deref().is_some_and(|n| n.starts_with(start));
    Ok(line(check.id, counted(&two, "2 tracked files"), counted(&one, "1 tracked files")))
}

/// A made-up key, put together here so this file holds none.
fn made_up() -> String {
    format!("{}{}", "ghp_", "q7Rm2Kx9".repeat(5))
}

async fn secrets(tools: &Tools) -> Result<String, String> {
    let temp = Temp::new().map_err(|e| e.to_string())?;
    let (with, without) = (temp.0.join("with"), temp.0.join("without"));
    repository(&with, &[("config.py", &format!("key = \"{}\"\n", made_up()))])?;
    repository(&without, &[("config.py", "password = \"${PASSWORD}\"\n")])?;
    let check = checks::check(checks::SECRETS).ok_or("no such check")?;
    let found = checks::run(check, &Resolved::Repo(with), tools).await;
    let clean = checks::run(check, &Resolved::Repo(without), tools).await;
    if let Outcome::Skipped(why) = &found.outcome {
        return Ok(format!("{}: skipped ({why})", check.id));
    }
    let hidden = found.found.iter().all(|f| !f.evidence.contains(&made_up()) && !f.place.contains(&made_up()));
    Ok(line(check.id, found.outcome == Outcome::Ran && found.found.len() == 1 && hidden && !code_patterns::scan(&made_up(), "x").is_empty(), clean.outcome == Outcome::Ran && clean.found.is_empty()))
}

/// A key that a later commit removed, and a history that never held one.
async fn history(tools: &Tools) -> Result<String, String> {
    let temp = Temp::new().map_err(|e| e.to_string())?;
    let (with, without) = (temp.0.join("with"), temp.0.join("without"));
    repository(&with, &[("config.py", &format!("key = \"{}\"\n", made_up()))])?;
    repository(&without, &[("config.py", "password = \"${PASSWORD}\"\n")])?;
    for dir in [&with, &without] {
        commit(dir)?;
    }
    std::fs::write(with.join("config.py"), "key = None\n").map_err(|e| e.to_string())?;
    git(&with, "add", &["--", "config.py"])?;
    commit(&with)?;
    let check = checks::check(checks::HISTORY).ok_or("no such check")?;
    let found = checks::run(check, &Resolved::Repo(with), tools).await;
    let clean = checks::run(check, &Resolved::Repo(without), tools).await;
    if let Outcome::Skipped(why) = &found.outcome {
        return Ok(format!("{}: skipped ({why})", check.id));
    }
    let right = found.outcome == Outcome::Ran && found.found.len() == 1 && found.found[0].severity == "high" && !found.found[0].evidence.contains(&made_up());
    Ok(line(check.id, right, clean.outcome == Outcome::Ran && clean.found.is_empty()))
}

/// The hardened git on a fixture of the self test, under a name of its own.
fn git(dir: &Path, sub: &str, args: &[&str]) -> Result<(), String> {
    let mut command = super::git::command(dir, sub, args)?;
    for who in ["AUTHOR", "COMMITTER"] {
        command.env(format!("GIT_{who}_NAME"), "selftest").env(format!("GIT_{who}_EMAIL"), "selftest@localhost");
    }
    let status = command.output().map_err(|_| "git could not be started")?.status;
    if !status.success() {
        return Err("git could not build the fixture".into());
    }
    Ok(())
}

fn commit(dir: &Path) -> Result<(), String> {
    git(dir, "commit", &["-q", "-m", "fixture"])
}

/// A tracked `.env` and a privileged container, and a repository with neither.
async fn files(tools: &Tools) -> Result<String, String> {
    let temp = Temp::new().map_err(|e| e.to_string())?;
    let (with, without) = (temp.0.join("with"), temp.0.join("without"));
    repository(&with, &[(".env", "fixture\n"), ("compose.yml", "image: app:1.2\nprivileged: true\n")])?;
    repository(&without, &[("compose.yml", "image: app:1.2\nprivileged: false\n")])?;
    let check = checks::check(checks::FILES).ok_or("no such check")?;
    let found = checks::run(check, &Resolved::Repo(with), tools).await;
    let clean = checks::run(check, &Resolved::Repo(without), tools).await;
    if let Outcome::Skipped(why) = &found.outcome {
        return Ok(format!("{}: skipped ({why})", check.id));
    }
    Ok(line(check.id, found.outcome == Outcome::Ran && found.found.len() == 2, clean.outcome == Outcome::Ran && clean.found.is_empty()))
}

async fn proof(code: &CodeEnv) -> Result<String, String> {
    let check = checks::check(checks::PROOF).ok_or("no such check")?;
    let site = Resolved::Site { host: "fixture.example".into(), token: "0123".into() };
    let outcome = |address, body| {
        let f = Arc::new(Fixture { address, body });
        let tools = Tools { resolver: f.clone(), fetcher: f, code: code.clone(), ssh: Ssh::none(), now: 0 };
        let site = &site;
        async move { checks::run(check, site, &tools).await.outcome }
    };
    let right = outcome("93.184.216.34", "kagent-check=0123").await == Outcome::Ran;
    let wrong = outcome("93.184.216.34", "kagent-check=9999").await != Outcome::Ran && outcome("127.0.0.1", "kagent-check=0123").await != Outcome::Ran;
    Ok(line(check.id, right, wrong))
}

/// The time the server fixtures are judged at.
const NOW: i64 = 1_800_000_000;

/// The rows of a made-up server: nothing is started and no server is asked.
fn server_found(id: &str, given: &[(&str, &str)]) -> usize {
    let answer: String = given.iter().map(|(row, text)| format!("@t b {row}\n{text}\n@t e {row} 0\n")).collect();
    server_check::judge(id, &server_rows::parse(&answer, "t"), NOW).map_or(0, |j| j.hits.len())
}

/// Rows of an answer: their names and what they printed.
type Given = &'static [(&'static str, &'static str)];

/// The rows each server check must find something in, and those it must not.
fn server_fixture(id: &str) -> Option<String> {
    let (bad, good): (Given, Given) = match id {
        checks::SERVER_LISTEN => (&[("listen", "tcp LISTEN 0 1 0.0.0.0:6379 0.0.0.0:*")], &[("listen", "tcp LISTEN 0 1 127.0.0.1:6379 0.0.0.0:*")]),
        checks::SERVER_SSH => (&[("sshd-t", "passwordauthentication yes")], &[("sshd-t", "passwordauthentication no")]),
        checks::SERVER_UPDATES => (&[("apt", "Inst a [1] (2 Ubuntu:24.04/noble-security [amd64])")], &[("apt", ""), ("lists", "1800000000")]),
        checks::SERVER_SERVICES => (
            &[("firewall-units", "inactive\ninactive\ninactive"), ("ufw", "Status: inactive"), ("nft", "0")],
            &[("firewall-units", "inactive\nactive\ninactive"), ("ufw", "Status: inactive"), ("nft", "0")],
        ),
        checks::SERVER_FILES => (&[("secrets", "644 root 1 /etc/shadow")], &[("secrets", "640 root 1 /etc/shadow")]),
        checks::SERVER_LOGS => (&[("journal-first", "2027-01-10"), ("logs", "")], &[("journal-first", "2026-09-01"), ("logs", "")]),
        _ => return None,
    };
    Some(line(id, server_found(id, bad) == 1, server_found(id, good) == 0))
}

/// One check of the table, or all of them.
pub async fn run(check: Option<&str>, sandbox: Arc<dyn SandboxProbe>) -> Result<String, String> {
    if check.is_some_and(|c| checks::check(c).is_none()) {
        return Err("there is no such check".into());
    }
    let unused = Arc::new(Fixture { address: "127.0.0.1", body: "" });
    let code = CodeEnv { sandbox, prlimit: kagent_core::sandbox::gitread::prlimit(), key: Some(rand::random()), limits: Limits::default() };
    let tools = Tools { resolver: unused.clone(), fetcher: unused, code: code.clone(), ssh: Ssh::none(), now: 0 };
    let mut out = vec!["Self test on built fixtures; no target was touched.".to_string()];
    for c in checks::CHECKS.iter().filter(|c| check.is_none_or(|w| w == c.id)) {
        out.push(match c.id {
            checks::INVENTORY => inventory(&tools).await?,
            checks::PROOF => proof(&code).await?,
            checks::SECRETS => secrets(&tools).await?,
            checks::HISTORY => history(&tools).await?,
            checks::FILES => files(&tools).await?,
            checks::TLS | checks::HEADERS | checks::PUBLIC_FILES => super::site_selftest::run(c.id).await,
            _ => server_fixture(c.id).unwrap_or_else(|| format!("{}: no self test", c.id)),
        });
    }
    if check.is_none() {
        out.push(super::signs_selftest::run());
    }
    Ok(out.join("\n"))
}
