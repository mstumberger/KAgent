//! The check `secrets` (security-checks.md section 16.2): the shapes of a secret in the tracked files.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::beneath::{self, Beneath};
use super::checks::{Outcome, Report, Unread};
use super::code::{self, go_on, CodeEnv, Looked, Skipped};
use super::code_findings::{Judged, Sightings, CAVEAT, CAVEAT_EXAMPLE};
use super::git::Runner;

pub const TITLE: &str = "a key or password is written in a tracked file";
pub const FIX: &str = "Change this key or password where it is used first, then take it out of the code. Removing the line does not help: the history keeps it.";

/// The tracked names of `dir`, listed by git in the sandbox, within the limit; or how the check ends.
pub async fn listed(dir: &Path, env: &CodeEnv) -> Result<Vec<Vec<u8>>, Outcome> {
    let names = Runner::boxed(env).await?.tracked(dir).await.map_err(Runner::ended)?;
    if names.len() > env.limits.files {
        return Err(Outcome::Failed("too many files".into()));
    }
    Ok(names)
}

fn read(dir: &Path, names: &[Vec<u8>], env: &CodeEnv, key: &[u8], stop: &AtomicBool) -> Result<(Sightings, Skipped), &'static str> {
    let mut seen = Sightings::default();
    let mut skipped = Skipped::default();
    let folder = Beneath::open(dir)?;
    for name in names {
        go_on(stop)?;
        match folder.file(name).map_or_else(|what| what, |file| beneath::text(file, env.limits.file)) {
            Looked::Text(text) => {
                skipped.read += 1;
                seen.add(key, name, &text, 1, false, stop)?;
            }
            Looked::Binary => {
                skipped.binary += 1;
                skipped.unread.push(name.clone());
            }
            Looked::Large => {
                skipped.large += 1;
                skipped.unread.push(name.clone());
            }
            Looked::NotAFile => {
                skipped.not_files += 1;
                skipped.unread.push(name.clone());
            }
            Looked::Gone => {
                skipped.gone += 1;
                skipped.unread.push(name.clone());
            }
            Looked::Unreadable => return Err("a tracked file could not be read"),
        }
    }
    Ok((seen, skipped))
}

/// The fingerprints of what the tracked files hold, for the check of the history.
pub async fn fingerprints(dir: &Path, env: &CodeEnv) -> Result<HashSet<String>, Outcome> {
    let key = env.fingerprint_key()?;
    let names = listed(dir, env).await?;
    let (dir, env) = (dir.to_path_buf(), env.clone());
    code::blocking(move |stop| Ok(read(&dir, &names, &env, &key, stop)?.0.all.into_iter().map(|s| s.fingerprint).collect())).await
}

pub async fn secrets(dir: &Path, env: &CodeEnv) -> Report {
    let key = match env.fingerprint_key() {
        Ok(key) => key,
        Err(outcome) => return Report::ended(outcome),
    };
    let names = match listed(dir, env).await {
        Ok(names) => names,
        Err(outcome) => return Report::ended(outcome),
    };
    let (dir, env) = (dir.to_path_buf(), env.clone());
    let done = code::blocking(move |stop| {
        let (seen, skipped) = read(&dir, &names, &env, &key, stop)?;
        let mut report = seen.report(&dir.to_string_lossy(), skipped.note(), FIX, stop, |_, s| {
            let (severity, caveat) = if s.example { ("low", CAVEAT_EXAMPLE) } else { ("high", CAVEAT) };
            Judged { commit: None, severity, title: TITLE, caveat }
        })?;
        report.unread = skipped.unread.into_iter().map(Unread::File).collect();
        Ok(report)
    });
    done.await.unwrap_or_else(Report::ended)
}
