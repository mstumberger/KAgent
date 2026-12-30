//! The check `secrets` (security-checks.md section 16.2): the shapes of a secret in the tracked files.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::checks::{Outcome, Report, FINDINGS_MAX};
use super::code::{self, Cancel, CodeEnv, Looked, Skipped, NO_SANDBOX};
use super::code_findings::{Sightings, CAVEAT, CAVEAT_EXAMPLE};
use super::git::Runner;

pub const TITLE: &str = "a key or password is written in a tracked file";
pub const FIX: &str = "Change this key or password where it is used first, then take it out of the code. Removing the line does not help: the history keeps it.";

/// The tracked names of `dir`, listed by git in the sandbox, within the limit; or how the check ends.
pub async fn listed(dir: &Path, env: &CodeEnv) -> Result<Vec<Vec<u8>>, Outcome> {
    let names = Runner::boxed(env).await?.tracked(dir).await.map_err(|why| match why {
        NO_SANDBOX => Outcome::Skipped(why.into()),
        _ => Outcome::Failed(why.into()),
    })?;
    if names.len() > env.limits.files {
        return Err(Outcome::Failed("too many files".into()));
    }
    Ok(names)
}

fn read(dir: &Path, names: &[Vec<u8>], env: &CodeEnv, stop: &AtomicBool) -> Result<(Sightings, Skipped), &'static str> {
    let mut seen = Sightings::default();
    let mut skipped = Skipped::default();
    for name in names {
        if stop.load(Ordering::SeqCst) {
            return Err("stopped");
        }
        match code::look(dir, name, env.limits.file) {
            Looked::Text(text) => {
                skipped.read += 1;
                seen.add(&env.key, name, &text, 1, false);
            }
            Looked::Binary => skipped.binary += 1,
            Looked::Large => skipped.large += 1,
            Looked::NotAFile => skipped.not_files += 1,
            Looked::Gone => skipped.gone += 1,
            Looked::Unreadable => return Err("a tracked file could not be read"),
        }
    }
    Ok((seen, skipped))
}

/// What the tracked files hold, read on a blocking thread that ends when the check is given up.
pub async fn sightings(dir: &Path, env: &CodeEnv) -> Result<(Sightings, Skipped), Outcome> {
    let names = listed(dir, env).await?;
    let cancel = Cancel::default();
    let (dir, env, stop): (PathBuf, CodeEnv, _) = (dir.to_path_buf(), env.clone(), cancel.flag());
    let done = tokio::task::spawn_blocking(move || read(&dir, &names, &env, &stop)).await;
    done.map_err(|_| Outcome::Failed("the files could not be read".into()))?.map_err(|why| Outcome::Failed(why.into()))
}

pub async fn secrets(dir: &Path, env: &CodeEnv) -> Report {
    let (seen, skipped) = match sightings(dir, env).await {
        Ok(x) => x,
        Err(outcome) => return Report::ended(outcome),
    };
    if seen.all.len() > FINDINGS_MAX {
        return Report::ended(Outcome::Failed(format!("too many findings: {}", seen.all.len())));
    }
    let mut report = Report::ended(Outcome::Ran);
    report.note = Some(skipped.note());
    report.assets = seen.assets(&dir.to_string_lossy());
    report.found = seen
        .all
        .iter()
        .map(|s| {
            let (severity, caveat) = if s.example { ("low", CAVEAT_EXAMPLE) } else { ("high", CAVEAT) };
            seen.finding(s, None, severity, TITLE, caveat, FIX)
        })
        .collect();
    report
}
