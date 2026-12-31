//! One run of a deep audit (security-checks.md section 21.4; security work): the files are read and counted, then area by area a model
//! reports candidates, code holds each against the files, and a second conversation tries to disprove it. Only what survives is stored.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::checks::{Check, Found, Outcome, Report, Review};
use super::code;
use super::code_tree;
use super::deep_ask::{Asker, Early, Talk, Used, AUDIT_MINUTES_MAX, AUDIT_REQUESTS_MAX};
use super::deep_files::Files;
use super::deep_model::{Brain, Reader, NO_MODEL};
use super::deep_plan::{self as plan, Candidate, AREAS, CANDIDATES_MAX, CAVEAT, DISPROVE_STEPS};
use super::deep_tools::numbered;
use super::findings::Finding;
use super::runs::Started;
use super::settings::{Kind, Target};
use super::{internal, Refusal, SecCheck};

/// Not in the table of checks: only the owner's own route starts it, and the tool cannot name it.
pub const DEEP_AUDIT: Check = Check { id: "deep-audit", kinds: &[Kind::Repo], title: "Deep audit", version: 1 };
/// The run of a retest of one of its findings, which asks no model.
pub const DEEP_RETEST: Check = Check { id: "deep-audit-retest", kinds: &[Kind::Repo], title: "Deep audit, one finding again", version: 1 };

/// Lines shown around a candidate, and the most bytes of them.
const AROUND: usize = 20;
const CODE_MAX: usize = 8 * 1024;
/// Open findings of the code check that are named to the model.
const KNOWN_MAX: usize = 40;

/// What the module keeps for audits.
#[derive(Default)]
pub struct Deep {
    pub brain: OnceLock<Brain>,
    going: Mutex<HashMap<String, Going>>,
}

#[derive(Clone)]
struct Going {
    run: String,
    since: i64,
    used: Arc<Used>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoingView {
    run: String,
    since: i64,
    requests: u32,
    area: u32,
    areas: usize,
}

/// Takes the run off the page's list however it ends.
struct Shown<'a>(&'a SecCheck, String);

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        self.0.going().remove(&self.1);
    }
}

/// The bytes that tell a finding apart: its path, its class and the hash of its lines, so lines that only moved are the same finding.
fn raw_of(file: &str, class: &str, hash: &str) -> Vec<u8> {
    format!("{file}\0{class}\0{hash}").into_bytes()
}

pub(super) fn found(class: &'static plan::Class, file: &str, first: usize, lines: usize, hash: &str) -> Found {
    let place = format!("{file}:{first}-{}", first + lines - 1);
    Found {
        severity: class.severity,
        title: class.title,
        evidence: format!("place: {place}\nclass: {}\nkeyed hash of the lines: {hash}\nfound by review, not tested; the lines themselves are not kept", class.id),
        place,
        raw: raw_of(file, class.id, hash),
        caveat: CAVEAT,
        fix: class.fix,
        asset: "file",
    }
}

/// The model's name with its provider's: a name can come from a provider's own list.
fn shown_name(r: &Reader) -> String {
    crate::net::guard::clean::line(&r.name, 120)
}

/// What a run gathers. It stands outside the future that works, so what survived is there when the run ends early.
#[derive(Default)]
struct Gathered {
    found: Vec<Found>,
    reviews: Vec<Review>,
    raws: HashSet<Vec<u8>>,
    confirmed: Vec<String>,
    finished: usize,
    unreadable: usize,
    dropped: usize,
    twins: usize,
    over: usize,
}

impl SecCheck {
    fn going(&self) -> std::sync::MutexGuard<'_, HashMap<String, Going>> {
        self.deep.going.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The owner's deep audit of a repository (section 21): no check of the table, so `start` and the tool cannot start it.
    pub async fn start_deep_audit(self: &Arc<Self>, target: &str, who: &str) -> Result<Started, Refusal> {
        self.start_deep(target, &DEEP_AUDIT, who, None).await
    }

    pub(super) async fn start_deep(self: &Arc<Self>, target: &str, check: &'static Check, who: &str, retested: Option<Finding>) -> Result<Started, Refusal> {
        if !self.config().enabled {
            return Err(Refusal::new("off", "security checks are switched off"));
        }
        let target = self.target(target)?;
        if target.kind != Kind::Repo {
            return Err(Refusal::new("wrong_kind", "a deep audit reads a repository only"));
        }
        self.launch(target, check, who, retested).await
    }

    /// The most time one audit may take, with some for the end of it.
    pub(super) fn deep_limit(&self) -> Duration {
        let time = self.deep.brain.get().map_or(Duration::ZERO, |b| b.limits.time);
        time.min(Duration::from_secs(AUDIT_MINUTES_MAX * 60)) + Duration::from_secs(60)
    }

    /// What the page shows of a repository's audit: the switch, the model that would be used or why there is none, and how far it is.
    pub fn deep_view(&self, t: &Target) -> Result<serde_json::Value, Refusal> {
        let mut v = serde_json::json!({"cloudCode": t.cloud_code, "requestsMax": AUDIT_REQUESTS_MAX, "minutesMax": AUDIT_MINUTES_MAX});
        let shown = |r: Reader| serde_json::json!({"name": shown_name(&r), "local": r.local});
        match self.deep_reader(t) {
            Ok(r) => v["model"] = shown(r),
            Err(why) => v["problem"] = why.message.into(),
        }
        if let Some(r) = Some(t).filter(|t| !t.cloud_code).and_then(|t| self.reader_if(t, true).ok()) {
            v["modelIfCloud"] = shown(r);
        }
        if let Some(g) = self.going().get(&t.id) {
            let view = GoingView { run: g.run.clone(), since: g.since, requests: g.used.requests.load(Ordering::SeqCst), area: g.used.area.load(Ordering::SeqCst), areas: AREAS.len() };
            v["going"] = serde_json::to_value(view).map_err(internal)?;
        }
        if let Some(run) = self.store.last_run_of(&t.id, DEEP_AUDIT.id).map_err(internal)? {
            v["last"] = serde_json::to_value(run).map_err(internal)?;
        }
        Ok(v)
    }

    /// The run itself. Dropping it (Stop) ends the request that is going on.
    pub(super) async fn deep_audit(&self, dir: &Path, target: &Target, reader: Option<&Reader>, run: &str, stop: CancellationToken) -> Report {
        let failed = |why: &str| Report::ended(Outcome::Failed(why.into()));
        let (Some(brain), Some(reader)) = (self.deep.brain.get(), reader) else { return failed(NO_MODEL) };
        let until = Instant::now() + brain.limits.time.min(Duration::from_secs(AUDIT_MINUTES_MAX * 60));
        let env = self.code_env();
        let key = match env.fingerprint_key() {
            Ok(key) => key,
            Err(outcome) => return Report::ended(outcome),
        };
        let opened = async {
            let names = code_tree::listed(dir, &env).await?;
            let (dir, max) = (dir.to_path_buf(), env.limits.file);
            code::blocking(move |stop| Files::open(&dir, &names, max, stop)).await
        };
        // The limit of the files is held here, before any request (A6).
        let files = match tokio::time::timeout_at(until, opened).await {
            Ok(Ok(files)) => Arc::new(files),
            Ok(Err(outcome)) => return Report::ended(outcome),
            Err(_) => return failed("the files could not be read in time"),
        };
        if files.names().next().is_none() {
            return failed("there is no file a model could read");
        }
        let used = Arc::new(Used::default());
        self.going().insert(target.id.clone(), Going { run: run.to_string(), since: self.now(), used: used.clone() });
        let _shown = Shown(self, target.id.clone());
        let asker = Asker { sec: self, brain, target, reader, files, used, until, stop };
        let mut got = Gathered::default();
        let early = self.areas(&asker, &key, &mut got).await.err();
        self.told(&asker, got, early)
    }

    async fn areas(&self, asker: &Asker<'_>, key: &[u8], got: &mut Gathered) -> Result<(), Early> {
        let known: Vec<String> = self
            .store
            .findings(Some(&asker.target.id), Some("open"), self.now())
            .unwrap_or_default()
            .iter()
            .filter(|f| f.check != DEEP_AUDIT.id && !asker.files.holds_value(&f.place))
            .take(KNOWN_MAX)
            .map(|f| format!("{}: {}", f.place, f.title))
            .collect();
        for (n, area) in (1..).zip(&AREAS) {
            asker.used.area.store(n, Ordering::SeqCst);
            let talk = Talk { system: &plan::area_system(), first: plan::area_first(area, asker.files.names().count(), &known, &got.confirmed), steps: plan::AREA_STEPS, shape: plan::area_shape() };
            let Some((mut candidates, bad)) = asker.talk(talk, plan::candidates).await? else {
                got.unreadable += 1;
                continue;
            };
            got.dropped += bad;
            got.over += candidates.len().saturating_sub(CANDIDATES_MAX);
            candidates.truncate(CANDIDATES_MAX);
            for c in candidates {
                self.second_look(asker, key, c, got).await?;
            }
            got.finished += 1;
        }
        Ok(())
    }

    /// Rule A7: the lines must exist, then a fresh conversation must fail to disprove it.
    async fn second_look(&self, asker: &Asker<'_>, key: &[u8], c: Candidate, got: &mut Gathered) -> Result<(), Early> {
        let lines = c.to - c.from + 1;
        let text = asker.files.text(&c.file).ok();
        let Some((text, hash)) = text.and_then(|t| t.hash(key, c.from, lines).map(|h| (t, h))) else {
            got.dropped += 1;
            return Ok(());
        };
        let raw = raw_of(&c.file, c.class.id, &hash);
        // Kept as one finding, and said: the same lines can stand at a second place of the file.
        if got.raws.contains(&raw) {
            got.twins += 1;
            return Ok(());
        }
        if !text.says_something(c.from, lines) || asker.files.holds_value(&c.claim) {
            got.dropped += 1;
            return Ok(());
        }
        let (code, _) = numbered(&text.shown, c.from.saturating_sub(AROUND).max(1), c.to + AROUND, CODE_MAX);
        let talk = Talk { system: &plan::disprove_system(), first: plan::disprove_first(&c, &code), steps: DISPROVE_STEPS, shape: plan::disprove_shape() };
        if asker.talk(talk, plan::kept).await? != Some(true) {
            got.dropped += 1;
            return Ok(());
        }
        got.raws.insert(raw.clone());
        got.confirmed.push(format!("{}:{}-{} {}", c.file, c.from, c.to, c.class.id));
        got.found.push(found(c.class, &c.file, c.from, lines, &hash));
        got.reviews.push(Review { raw, claim: c.claim, lines });
        Ok(())
    }

    fn told(&self, asker: &Asker<'_>, got: Gathered, early: Option<Early>) -> Report {
        let requests = asker.used.requests.load(Ordering::SeqCst);
        let mut note = Vec::new();
        if let Some(early) = early {
            note.push(format!("partial: {}", early.why()));
        } else if got.unreadable > 0 {
            note.push(format!("partial: {} of {} areas gave no usable answer", got.unreadable, AREAS.len()));
        }
        note.push(format!("{} of {} areas read, {requests} of at most {} model requests used", got.finished, AREAS.len(), asker.brain.limits.requests.min(AUDIT_REQUESTS_MAX)));
        note.push(format!("read by {}", shown_name(asker.reader)));
        note.extend(asker.files.told());
        note.push(format!("{} kept, {} dropped", got.found.len(), got.dropped));
        let refused = asker.used.refused.load(Ordering::SeqCst);
        for (n, what) in [(got.twins, "with the same lines as another finding"), (got.over, "more candidates than are looked at"), (refused as usize, "calls of a tool that does not exist, refused")] {
            if n > 0 {
                note.push(format!("{n} {what}"));
            }
        }
        // Nothing was read to the end, so nothing is said of this repository.
        let outcome = match (got.finished, early) {
            (0, Some(early)) => Outcome::Failed(early.why().into()),
            (0, None) => Outcome::Failed("the model gave no usable answer".into()),
            _ => Outcome::Ran,
        };
        Report { note: Some(note.join("; ")), found: got.found, reviews: got.reviews, ..Report::ended(outcome) }
    }
}
