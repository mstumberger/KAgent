//! The retest of a review finding (security-checks.md section 21.5; security work): no model is asked. The lines the finding is about are
//! looked for in the file as it is now, by their keyed hash.

use std::path::Path;
use std::sync::Arc;

use rusqlite::OptionalExtension;

use super::checks::{Outcome, Report};
use super::code;
use super::code_tree;
use super::deep_files;
use super::deep_plan::class_of;
use super::deep_run::{found, DEEP_RETEST};
use super::findings::Finding;
use super::runs::Started;
use super::store::Store;
use super::{Refusal, SecCheck};

const NOT_KEPT: &str = "what the finding is about is no longer kept";

impl Store {
    /// The `raw` bytes of a review finding and how many lines it is about.
    fn review_of(&self, finding: &str) -> rusqlite::Result<Option<(Vec<u8>, usize)>> {
        self.conn().query_row("SELECT raw,lines FROM reviews WHERE finding=?1", [finding], |r| Ok((r.get(0)?, usize::try_from(r.get::<_, i64>(1)?).unwrap_or(0)))).optional()
    }
}

impl SecCheck {
    /// By the run path of every run, under an id of its own, so the page still shows the last audit.
    pub(super) async fn deep_retest(self: &Arc<Self>, finding: Finding, who: &str) -> Result<Started, Refusal> {
        let target = finding.target.clone();
        self.start_deep(&target, &DEEP_RETEST, who, Some(finding)).await
    }

    pub(super) async fn deep_look(&self, dir: &Path, finding: Option<&Finding>) -> Report {
        match self.looked(dir, finding).await {
            Ok(report) => report,
            Err(outcome) => Report::ended(outcome),
        }
    }

    async fn looked(&self, dir: &Path, finding: Option<&Finding>) -> Result<Report, Outcome> {
        let not_kept = || Outcome::Failed(NOT_KEPT.into());
        let env = self.code_env();
        let key = env.fingerprint_key()?;
        let (raw, lines) = finding.and_then(|f| self.store.review_of(&f.id).ok().flatten()).ok_or_else(not_kept)?;
        let words: Vec<String> = raw.split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        let [file, class, hash] = words.as_slice() else { return Err(not_kept()) };
        let class = class_of(class).ok_or_else(not_kept)?;
        let tracked = code_tree::listed(dir, &env).await?.iter().any(|n| n == file.as_bytes());
        let (dir, path, wanted, max) = (dir.to_path_buf(), file.clone(), hash.clone(), env.limits.file);
        let at = code::blocking(move |_| if tracked { deep_files::one(&dir, &path, max).map(|t| t.find(&key, &wanted, lines)) } else { Ok(None) }).await?;
        let mut report = Report::ended(Outcome::Ran);
        match at {
            Some(first) => report.found.push(found(class, file, first, lines, hash)),
            None => report.closed.push(raw),
        }
        Ok(report)
    }
}
