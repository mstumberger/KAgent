//! The one way KAgent starts git where a worker may have written (workflows.md section 29.9, security work): a run's worktree, a
//! project a planner works in, the diff view of either. Before each call the folder's git folder is checked (`gitdir_problem`); every
//! call has hooks, fsmonitor, submodules, external diff and text conversion off, and the variables that move git elsewhere removed.
//! Every place in the workspace that starts git is listed in `STARTERS` with its verdict; a test fails on a new one.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sandbox::checks::git_layout;

pub mod push;

/// The subcommands that reach another machine (or another repository): the hardened way refuses each; the only transport is
/// `push::run`, the one push of workflows.md section 30.7.
const TRANSPORTS: [&str; 16] = ["push", "fetch", "pull", "clone", "ls-remote", "archive", "submodule", "bundle", "send-pack", "fetch-pack", "http-push", "remote-ext", "remote-fd", "upload-pack", "receive-pack", "request-pull"];

/// The flags before the subcommand: no pager, no optional locks, no hook, no fsmonitor, no submodule entered, no signing or editor.
pub const FLAGS: [&str; 28] = [
    "--no-pager",
    "--no-optional-locks",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.quotepath=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "diff.ignoreSubmodules=all",
    "-c",
    "status.submoduleSummary=false",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "core.editor=true",
    "-c",
    "diff.external=",
    // No detached `git gc` or maintenance started by an end commit in the owner's repository (coders.md section 8.2).
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
    // No transport (a lazy fetch of a partial clone), no gpg or ssh program to check a signature (coders.md section 8.2).
    "-c",
    "protocol.allow=never",
    "-c",
    "log.showSignature=false",
];

/// The flags right after the subcommand. `--ignore-submodules=all` on the command line wins over a `.gitmodules` the worker wrote
/// (`ignore = none`), which the configuration flag does not.
pub fn sub_flags(sub: &str) -> &'static [&'static str] {
    match sub {
        "diff" => &["--no-ext-diff", "--no-textconv", "--ignore-submodules=all"],
        "log" | "show" => &["--no-ext-diff", "--no-textconv", "--no-show-signature"],
        "status" => &["--ignore-submodules=all"],
        _ => &[],
    }
}

/// The variables of the environment removed from every call: they move git to another repository, index or configuration.
pub fn env_to_remove() -> Vec<String> {
    let mut out: Vec<String> = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_NAMESPACE", "GIT_PREFIX", "GIT_EXTERNAL_DIFF", "GIT_ALTERNATE_OBJECT_DIRECTORIES"].iter().map(|s| s.to_string()).collect();
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy().to_string();
        if k.starts_with("GIT_CONFIG") && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The full argv of a call (`git -C <dir> FLAGS [pre] <sub> <sub_flags> <args>`), after the check of the folder's git folder. A
/// transport is refused here (`remote` only as `get-url --push <name>`): the one push builds its argv in `push`.
pub fn argv(dir: &Path, pre: &[&str], sub: &str, args: &[&str]) -> Result<Vec<String>, String> {
    if TRANSPORTS.contains(&sub) || (sub == "remote" && !matches!(args, ["get-url", "--push", _])) {
        return Err(format!("git {sub} is a transport: KAgent starts none (the one push is workflows.md section 30.7)"));
    }
    argv_any(dir, pre, sub, args)
}

/// `argv` without the refusal of a transport: for `push` only.
fn argv_any(dir: &Path, pre: &[&str], sub: &str, args: &[&str]) -> Result<Vec<String>, String> {
    if let Some(why) = gitdir_problem(dir) {
        return Err(why);
    }
    let mut v = vec!["git".to_string(), "-C".into(), dir.to_string_lossy().to_string()];
    v.extend(FLAGS.iter().chain(pre).map(|s| s.to_string()));
    v.push(sub.to_string());
    v.extend(sub_flags(sub).iter().chain(args).map(|s| s.to_string()));
    Ok(v)
}

/// A `Command` for the call, the environment cleaned. `fake` is a test's stand-in for `git`: a shell script started as
/// `/bin/sh <script>`, never executed itself (a script a parallel test's fork still holds open for writing cannot be executed:
/// "Text file busy").
pub fn command_with(fake: Option<&Path>, dir: &Path, pre: &[&str], sub: &str, args: &[&str]) -> Result<Command, String> {
    let argv = argv(dir, pre, sub, args)?;
    crate::footprint::note_spawn("git");
    Ok(match fake {
        Some(script) => {
            let mut c = Command::new("/bin/sh");
            c.arg(script).args(&argv[1..]);
            clean_env(&mut c);
            c
        }
        None => bare_command(&argv),
    })
}

/// A `Command` for a full argv (`argv[0]` is `git`), the environment cleaned.
fn bare_command(argv: &[String]) -> Command {
    let mut cmd = Command::new(PathBuf::from(&argv[0]));
    cmd.args(&argv[1..]);
    clean_env(&mut cmd);
    cmd
}

fn clean_env(cmd: &mut Command) {
    cmd.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_LAZY_FETCH", "1");
    for k in env_to_remove() {
        cmd.env_remove(k);
    }
}

/// A `Command` for `git <sub> <args>` in `dir`, the one way.
pub fn command(dir: &Path, sub: &str, args: &[&str]) -> Result<Command, String> {
    command_with(None, dir, &[], sub, args)
}

/// `gitdir` as a file names it: an absolute path, or one relative to `base`.
fn resolve(base: &Path, named: &str) -> Option<PathBuf> {
    std::fs::canonicalize(base.join(named.trim())).ok()
}

/// Why KAgent runs no git in `dir`: its `.git` is a file (a linked worktree) whose git folder is not the one KAgent made, that is not
/// `<common>/worktrees/<name>` whose `gitdir` names this `.git` back (absolute, or relative to the git folder with
/// `worktree.useRelativePaths`), or, for a folder under a project's `.kagent`, whose shared git folder is not that project's
/// (`git_layout(project).common`, so a project that is itself a linked worktree works). A folder whose `.git` is a folder, or that has
/// none, is not checked here.
pub fn gitdir_problem(dir: &Path) -> Option<String> {
    let dotgit = dir.join(".git");
    let meta = std::fs::symlink_metadata(&dotgit).ok()?;
    let bad = |why: &str| Some(format!("{}: its git folder is not the one KAgent made ({why}): KAgent runs no git in it", dir.display()));
    if meta.file_type().is_symlink() {
        return bad(".git is a symlink");
    }
    if meta.is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).unwrap_or_default();
    let Some(named) = text.lines().next().and_then(|l| l.strip_prefix("gitdir:")) else { return bad(".git does not name a git folder") };
    let Some(gitdir) = resolve(dir, named) else { return bad("the git folder it names does not exist") };
    let Ok(here) = std::fs::canonicalize(dir) else { return bad("the folder has no real path") };
    if gitdir.starts_with(&here) {
        return bad("the git folder lies inside the worktree");
    }
    // A submodule's checkout: its git folder is `<superproject>/.git/modules/...` and names this folder back as its work tree.
    // Never for a folder under `.kagent`: KAgent makes worktrees there, no submodules, and a worker can write `.git/modules`.
    let kagents = here.components().any(|c| c.as_os_str() == ".kagent");
    if !kagents && submodule_of(&here, &gitdir) {
        return None;
    }
    let Some(common) = gitdir.parent().filter(|p| p.file_name().is_some_and(|n| n == "worktrees")).and_then(Path::parent) else { return bad("it is not under a repository's worktrees folder") };
    let back = std::fs::read_to_string(gitdir.join("gitdir")).ok().and_then(|b| resolve(&gitdir, &b));
    if back != std::fs::canonicalize(&dotgit).ok() {
        return bad("the git folder does not name this worktree back");
    }
    // A worktree KAgent made lives in `<project>/.kagent/worktrees/`: its shared git folder is that project's.
    let parts: Vec<_> = here.components().collect();
    if let Some(i) = parts.iter().position(|c| c.as_os_str() == ".kagent") {
        let project: PathBuf = parts[..i].iter().collect();
        if git_layout(&project).map(|l| l.common).as_deref() != Some(common) {
            return bad("it is not the git folder of the project that holds the worktree");
        }
    }
    None
}

/// Whether `gitdir` is the git folder of the submodule checked out at `here`: under `<A>/.git/modules/` of a folder `A` above `here`
/// whose `.git` is a folder, without a `commondir` (not a linked worktree), and its `core.worktree` names `here` back.
fn submodule_of(here: &Path, gitdir: &Path) -> bool {
    let under_modules = here.ancestors().skip(1).any(|a| {
        let g = a.join(".git");
        std::fs::symlink_metadata(&g).is_ok_and(|m| m.is_dir()) && std::fs::canonicalize(g.join("modules")).is_ok_and(|m| gitdir.starts_with(m))
    });
    if !under_modules || gitdir.join("commondir").exists() {
        return false;
    }
    let config = std::fs::read_to_string(gitdir.join("config")).unwrap_or_default();
    let mut core = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            core = line.trim_start_matches('[').trim_end_matches(']').trim().eq_ignore_ascii_case("core");
        } else if let Some((k, v)) = line.split_once('=').filter(|_| core) {
            if k.trim().eq_ignore_ascii_case("worktree") {
                return resolve(gitdir, v.trim().trim_matches('"')).as_deref() == Some(here);
            }
        }
    }
    false
}

/// Every source file of the workspace that starts git itself, with its verdict (workflows.md section 29.9). A test walks the sources
/// and fails on a file that starts git and is not here, or one here that no longer does. Everything else that runs git in a tree a
/// worker may have written goes through this module: the engine (`workflow/gitrun.rs`), the reviewer's diff (`workflow/git.rs`), the
/// diff view (kagentd `diff/git.rs`, argv from `argv`) and the self queue's bar (kagentd `self_queue/bar.rs`).
pub const STARTERS: [(&str, &str); 4] = [
    ("crates/kagent-core/src/gitsafe.rs", "the one hardened way"),
    ("crates/kagentd/build.rs", "a build script over the owner's own checkout, not a worker's tree: `rev-parse` and `status` only (read-only), hooks and fsmonitor off, no network (install.md section 3)"),
    ("crates/kagentd/src/skills_sources/git.rs", "not a worker's tree: clones and updates a skill source in KAgent's own data folder, hooks off"),
    ("crates/kagentd/src/tracker/evidence/git.rs", "not a worker's tree's content: `git log` and `config user.email` of the owner's work folders read history only; a project's .git is read-only to workers"),
];

#[cfg(test)]
#[path = "gitsafe_tests.rs"]
pub(crate) mod tests;
