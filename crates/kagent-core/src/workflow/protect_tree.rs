//! The protected paths in the commits of a task (workflows.md section 31.3, security work): what is accepted from a worktree is a commit,
//! and a worker outside the sandbox can make git's index hold something else than the folder. Two commits are compared by git's object
//! ids: no index, no file of the folder and no filter has a part in it.

use std::collections::BTreeMap;

use super::gitrun::{Git, MAX_OUTPUT};
use super::protect_walk::Snapshot;
use super::writeset;

/// One line of `git diff --raw -z`: the new mode, the new object and the path.
fn rows(out: &str) -> Result<Vec<(&str, &str, &str)>, String> {
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    let mut rows = Vec::new();
    while let Some(meta) = fields.next() {
        let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let ([_, mode, _, id, _], Some(path)) = (parts.as_slice(), fields.next()) else { return Err("git's list of changes was not understood".into()) };
        rows.push((*mode, *id, path));
    }
    Ok(rows)
}

/// Whether the committed `mode` and `id` are what `base` holds for a path (a change from before the owner protected it).
fn same(git: &Git, mode: &str, id: &str, base: Option<&String>) -> Result<bool, String> {
    let Some(base) = base.filter(|b| *b != "absent" && *b != "folder") else { return Ok(mode == "000000") };
    let known = match mode {
        "100644" => git.blob_sha256(id)?,
        "100755" => format!("x:{}", git.blob_sha256(id)?),
        "120000" => format!("link:{}", git.blob_sha256(id)?),
        _ => return Ok(false),
    };
    // A link's entry goes on with what it leads to.
    Ok(*base == known || (mode == "120000" && base.strip_prefix(&known).is_some_and(|rest| rest.starts_with(':'))))
}

/// The protected paths whose content in the tree of `HEAD` or of `branch` is neither the one of the commit `from` nor the one of `base`,
/// each with the object that is there.
pub fn changed_in_commits(dir: &str, from: &str, branch: &str, patterns: &[String], base: &Snapshot) -> Result<BTreeMap<String, String>, String> {
    let git = Git::new(dir);
    let mut out = BTreeMap::new();
    let mut seen: Vec<String> = vec![from.to_string()];
    for rev in ["HEAD".to_string(), format!("refs/heads/{branch}")] {
        let tip = git.ok("rev-parse", &["--verify", &format!("{rev}^{{commit}}")])?;
        if seen.contains(&tip) {
            continue;
        }
        let got = git.run("diff", &["--raw", "-z", "--no-renames", "--no-abbrev", from, &tip, "--"])?;
        if !got.success {
            return Err(format!("the commit of the round could not be compared: {}", got.stderr));
        }
        if got.stdout.len() >= MAX_OUTPUT {
            return Err("the commit of the round changes too many files to be compared".into());
        }
        for (mode, id, path) in rows(&got.stdout)? {
            if !writeset::reserved(path) && writeset::matches_any(patterns, path) && !same(&git, mode, id, base.entries.get(path))? {
                out.insert(path.to_string(), format!("commit:{mode}:{id}"));
            }
        }
        seen.push(tip);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "protect_tree_tests.rs"]
mod tests;
