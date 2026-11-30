//! Commits (time-tracker.md section 11.2): `git log` in the work folders for the commits the owner's configured address wrote that
//! day. Read-only: `config user.email` and `log`; never a fetch, a diff or a file.

use super::{repos, Ctx, Item, Outcome};

const SOURCE: &str = "git";
const REPOS: usize = 40;

/// `hash <US> epoch <US> subject <RS>` records, as `git log --format=%H%x1f%at%x1f%s%x1e` prints them, inside `[from, to)`.
pub fn parse_log(text: &str, folder: &str, from: i64, to: i64) -> Vec<Item> {
    text.split('\u{1e}')
        .filter_map(|rec| {
            let mut f = rec.trim_matches(['\n', '\r']).split('\u{1f}');
            let (hash, at, subject) = (f.next()?.trim(), f.next()?.trim().parse::<i64>().ok()?, f.next()?.trim());
            (hash.len() >= 7 && (from..to).contains(&at)).then(|| Item::new(SOURCE, "commit", format!("commit:{hash}"), at, at, subject).detail(hash.chars().take(8).collect::<String>()).folder(folder))
        })
        .collect()
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    if ctx.cfg.work_folders.is_empty() {
        return Outcome::Unavailable("no work folders are set: git is read per repository, in the work folders".into());
    }
    if ctx.sys.which("git").is_none() {
        return Outcome::Unavailable("git is not installed".into());
    }
    let found = repos(ctx.cfg, REPOS);
    if found.is_empty() {
        return Outcome::Unavailable("no git repository found in the work folders".into());
    }
    let day = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%Y-%m-%dT%H:%M:%S+0000").to_string()).unwrap_or_default();
    let (since, until) = (day(ctx.from - 3600), day(ctx.to + 3600));
    let mut items: Vec<Item> = Vec::new();
    let mut quiet = 0;
    for repo in &found {
        let dir = repo.to_string_lossy().into_owned();
        let email = match ctx.sys.run("git", &["--no-pager", "-C", &dir, "config", "user.email"], None).await {
            Ok(e) if !e.trim().is_empty() => e.trim().to_string(),
            _ => {
                quiet += 1;
                continue;
            }
        };
        let author = format!("--author={}", regex::escape(&email));
        let (s, u) = (format!("--since={since}"), format!("--until={until}"));
        let args = ["--no-pager", "-C", dir.as_str(), "log", "--all", "--no-merges", author.as_str(), s.as_str(), u.as_str(), "--format=%H%x1f%at%x1f%s%x1e"];
        match ctx.sys.run("git", &args, None).await {
            Ok(out) => items.extend(parse_log(&out, &dir, ctx.from, ctx.to)),
            Err(_) => quiet += 1,
        }
    }
    if quiet == found.len() {
        return Outcome::Unavailable("git could not read any repository (no user.email set, or git failed)".into());
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.key.clone()));
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::evidence::sys::Sys;
    use crate::tracker::settings::TrackerSection;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_log_is_parsed_and_limited_to_the_day() {
        // Recorded shape: the format string of `git log`, with invented commits.
        let out = "aaaaaaaa1111\u{1f}1000100\u{1f}Fix the parser\u{1e}\nbbbbbbbb2222\u{1f}1000200\u{1f}Add a test: with colon\u{1e}\ncccccccc3333\u{1f}5\u{1f}Too early\u{1e}\nbroken line\u{1e}";
        let items = parse_log(out, "/w/r", 1_000_000, 1_086_400);
        assert_eq!(items.iter().map(|i| (i.start, i.title.as_str(), i.detail.as_str())).collect::<Vec<_>>(), [(1_000_100, "Fix the parser", "aaaaaaaa"), (1_000_200, "Add a test: with colon", "bbbbbbbb")]);
        assert_eq!(items[0].folder, "/w/r");
        assert_eq!(items[0].key, "commit:aaaaaaaa1111");
    }

    #[tokio::test]
    async fn the_collector_reads_log_in_each_repository_and_never_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let (work, bin) = (dir.path().join("work"), dir.path().join("bin"));
        std::fs::create_dir_all(work.join("a/.git")).unwrap();
        std::fs::create_dir_all(work.join("group/b/.git")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let log = dir.path().join("calls");
        // A fake git: answers config and log, records every call, and fails for anything that could reach the network or change a repository.
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> {}\ncase \"$*\" in\n *\" config user.email\") echo me@example.test;;\n *\" log \"*) h=abcdef0123456789${{3##*/}}; printf '%s\\037{}\\037Commit in %s\\036' \"$h\" \"$3\";;\n *) exit 9;;\nesac\n",
            log.display(),
            1_000_100
        );
        let p = bin.join("git");
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = TrackerSection { work_folders: vec![work.display().to_string()], ..Default::default() };
        let sys = Sys { home: dir.path().into(), path: Some(bin.into()), timeout: std::time::Duration::from_secs(5) };
        let ctx = Ctx { sys: &sys, cfg: &cfg, from: 1_000_000, to: 1_086_400 };
        let Outcome::Items(items) = collect(&ctx).await else { panic!("available") };
        assert_eq!(items.len(), 2, "one commit per repository: {items:?}");
        assert!(items.iter().all(|i| i.title.starts_with("Commit in ") && i.kind == "commit"));
        let calls = std::fs::read_to_string(&log).unwrap();
        for bad in ["fetch", "pull", "push", "remote", "diff", "show", "checkout"] {
            assert!(!calls.split_whitespace().any(|w| w == bad), "never {bad}: {calls}");
        }
        assert!(calls.contains("--author=me@example\\.test") && calls.contains("--no-merges"), "{calls}");
    }

    #[tokio::test]
    async fn without_git_or_work_folders_it_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let sys = Sys { home: dir.path().into(), path: Some(dir.path().into()), timeout: std::time::Duration::from_secs(1) };
        let mut cfg = TrackerSection::default();
        assert!(matches!(collect(&Ctx { sys: &sys, cfg: &cfg, from: 0, to: 1 }).await, Outcome::Unavailable(m) if m.contains("work folders")));
        cfg.work_folders = vec![dir.path().display().to_string()];
        assert!(matches!(collect(&Ctx { sys: &sys, cfg: &cfg, from: 0, to: 1 }).await, Outcome::Unavailable(m) if m.contains("git is not installed")));
    }
}
