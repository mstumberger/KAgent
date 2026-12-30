//! `selftest` (security-checks.md section 10): each check against fixtures built in a temporary folder, one that must be found and one
//! that must not. No registered target is touched and nothing leaves the machine.

use std::net::SocketAddr;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::Url;

use super::checks::{self, Outcome, Resolved, Tools};
use super::proof::{Answer, Fetcher};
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

/// A repository that tracks `files`.
fn repository(dir: &Path, files: &[&str]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for f in files {
        std::fs::write(dir.join(f), "fixture\n").map_err(|e| e.to_string())?;
    }
    for (sub, args) in [("init", vec!["-q"]), ("add", [vec!["-f", "--"], files.to_vec()].concat())] {
        let status = kagent_core::gitsafe::command(dir, sub, &args)?.output().map_err(|_| "git could not be started")?.status;
        if !status.success() {
            return Err("git could not build the fixture".into());
        }
    }
    Ok(())
}

fn line(check: &str, positive: bool, negative: bool) -> String {
    let word = |ok: bool| if ok { "ok" } else { "FAILED" };
    format!("{check}: positive {}, negative {}", word(positive), word(negative))
}

async fn inventory(tools: &Tools) -> Result<String, String> {
    let temp = Temp::new().map_err(|e| e.to_string())?;
    let (with, without) = (temp.0.join("with"), temp.0.join("without"));
    repository(&with, &[".env", "notes.txt"])?;
    repository(&without, &["notes.txt"])?;
    let check = checks::check(checks::INVENTORY).ok_or("no such check")?;
    let found = checks::run(check, &Resolved::Repo(with), tools).await;
    let clean = checks::run(check, &Resolved::Repo(without), tools).await;
    Ok(line(check.id, found.outcome == Outcome::Ran && found.found.len() == 1 && found.found[0].place == ".env", clean.outcome == Outcome::Ran && clean.found.is_empty()))
}

async fn proof() -> Result<String, String> {
    let check = checks::check(checks::PROOF).ok_or("no such check")?;
    let site = Resolved::Site { host: "fixture.example".into(), token: "0123".into() };
    let outcome = |address, body| {
        let f = Arc::new(Fixture { address, body });
        let tools = Tools { resolver: f.clone(), fetcher: f };
        let site = &site;
        async move { checks::run(check, site, &tools).await.outcome }
    };
    let right = outcome("93.184.216.34", "kagent-check=0123").await == Outcome::Ran;
    let wrong = outcome("93.184.216.34", "kagent-check=9999").await != Outcome::Ran && outcome("127.0.0.1", "kagent-check=0123").await != Outcome::Ran;
    Ok(line(check.id, right, wrong))
}

/// One check of the table, or all of them.
pub async fn run(check: Option<&str>) -> Result<String, String> {
    if check.is_some_and(|c| checks::check(c).is_none()) {
        return Err("there is no such check".into());
    }
    let unused = Arc::new(Fixture { address: "127.0.0.1", body: "" });
    let tools = Tools { resolver: unused.clone(), fetcher: unused };
    let mut out = vec!["Self test on built fixtures; no target was touched.".to_string()];
    for c in checks::CHECKS.iter().filter(|c| check.is_none_or(|w| w == c.id)) {
        out.push(match c.id {
            checks::INVENTORY => inventory(&tools).await?,
            checks::PROOF => proof().await?,
            _ => format!("{}: no self test", c.id),
        });
    }
    Ok(out.join("\n"))
}
