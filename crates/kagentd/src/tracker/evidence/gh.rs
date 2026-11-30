//! Pull requests and reviews (time-tracker.md section 11.2) through the `gh` command, when it is installed and logged in. Only
//! `gh auth status` and `gh search prs` are ever run: read-only, and no write, `api` or `auth token` call exists in this file.

use chrono::DateTime;
use serde::Deserialize;

use super::{Ctx, Item, Outcome};

const SOURCE: &str = "gh";
const FIELDS: &str = "title,url,createdAt,updatedAt,repository,state";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pr {
    title: String,
    url: String,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    repository: Repo,
    #[serde(default)]
    state: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Repo {
    #[serde(default)]
    name_with_owner: String,
}

fn ts(t: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(t).ok().map(|d| d.timestamp())
}

/// The JSON `gh search prs --json title,url,createdAt,updatedAt,repository,state` prints, as items of `kind` (`pr` or `review`) inside `[from, to)`.
/// From documentation, not recorded.
pub fn parse(json: &str, kind: &str, from: i64, to: i64) -> Result<Vec<Item>, String> {
    let prs: Vec<Pr> = serde_json::from_str(json).map_err(|e| format!("gh printed something that is not a list of pull requests: {e}"))?;
    Ok(prs
        .into_iter()
        .filter_map(|p| {
            let (created, updated) = (ts(&p.created_at)?, ts(&p.updated_at)?);
            let at = [created, updated].into_iter().find(|t| (from..to).contains(t))?;
            let number = p.url.rsplit('/').next().unwrap_or("");
            let action = if kind == "review" { "reviewed" } else if (from..to).contains(&created) { "opened" } else { "updated" };
            Some(Item::new(SOURCE, kind, format!("{kind}:{}", p.url), at, at, p.title).detail(format!("{} #{number} {action} ({})", p.repository.name_with_owner, p.state.to_lowercase())))
        })
        .collect())
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    if ctx.sys.which("gh").is_none() {
        return Outcome::Unavailable("gh is not installed".into());
    }
    if ctx.sys.run("gh", &["auth", "status"], None).await.is_err() {
        return Outcome::Unavailable("gh is not logged in (run `gh auth login`)".into());
    }
    let day = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let updated = format!("--updated={}..{}", day(ctx.from - 86_400), day(ctx.to));
    let (mut items, mut errors) = (Vec::new(), Vec::new());
    for (flag, kind) in [("--author=@me", "pr"), ("--reviewed-by=@me", "review")] {
        match ctx.sys.run("gh", &["search", "prs", flag, &updated, "--limit", "50", "--json", FIELDS], None).await.and_then(|o| parse(&o, kind, ctx.from, ctx.to)) {
            Ok(v) => items.extend(v),
            Err(e) => errors.push(e),
        }
    }
    if errors.len() == 2 {
        return Outcome::Unavailable(errors.join("; "));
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

    const JSON: &str = r#"[{"title":"Fix the parser","url":"https://github.test/acme/tool/pull/42","createdAt":"1970-01-12T13:50:00Z","updatedAt":"1970-01-12T15:00:00Z","repository":{"name":"tool","nameWithOwner":"acme/tool"},"state":"open"},
        {"title":"Old one","url":"https://github.test/acme/tool/pull/7","createdAt":"1969-12-01T00:00:00Z","updatedAt":"1969-12-02T00:00:00Z","repository":{"nameWithOwner":"acme/tool"},"state":"closed"}]"#;

    #[test]
    fn prs_of_the_day_and_nothing_else() {
        let items = parse(JSON, "pr", 1_000_000, 1_086_400).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].title.as_str(), items[0].detail.as_str(), items[0].start), ("Fix the parser", "acme/tool #42 opened (open)", 1_000_200));
        assert!(parse("not json", "pr", 0, 1).is_err());
    }

    fn fake(dir: &std::path::Path, body: &str) -> Sys {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let p = bin.join("gh");
        std::fs::write(&p, format!("#!/bin/sh\necho \"$*\" >> {}/calls\n{body}\n", dir.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        Sys { home: dir.into(), path: Some(bin.into()), timeout: std::time::Duration::from_secs(5) }
    }

    #[tokio::test]
    async fn it_runs_only_auth_status_and_search_and_says_when_not_logged_in() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = TrackerSection::default();
        let ok = fake(dir.path(), &format!("case \"$1 $2\" in \"auth status\") exit 0;; \"search prs\") echo '{}';; *) exit 9;; esac", JSON.replace('\n', "")));
        let ctx = Ctx { sys: &ok, cfg: &cfg, from: 1_000_000, to: 1_086_400 };
        let Outcome::Items(items) = collect(&ctx).await else { panic!("available") };
        assert_eq!(items.len(), 2, "one as author (pr), one as reviewer (review): {items:?}");
        let calls = std::fs::read_to_string(dir.path().join("calls")).unwrap();
        for line in calls.lines() {
            assert!(line.starts_with("auth status") || line.starts_with("search prs"), "{line}");
        }
        assert!(calls.contains("--author=@me") && calls.contains("--reviewed-by=@me"));
        let out = tempfile::tempdir().unwrap();
        let logged_out = fake(out.path(), "exit 1");
        assert!(matches!(collect(&Ctx { sys: &logged_out, ..ctx }).await, Outcome::Unavailable(m) if m.contains("not logged in")));
        let none = Sys { path: Some(out.path().into()), home: out.path().into(), timeout: std::time::Duration::from_secs(1) };
        assert!(matches!(collect(&Ctx { sys: &none, ..ctx }).await, Outcome::Unavailable(m) if m == "gh is not installed"));
    }
}
