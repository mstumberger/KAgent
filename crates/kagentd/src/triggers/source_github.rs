//! The source "a pull request changed on GitHub" (triggers.md section 7): the owner's `gh`, only through the guard of `readiness/gh.rs`,
//! one pinned query per repository. What a reading says is compared with what the trigger has seen (`compare`, a pure function); the first
//! reading only records.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Local, Utc};
use kagent_core::atomic::{write_with, Options};
use kagent_core::workflow::event::{Event, PrEvent};
use serde::{Deserialize, Serialize};

use super::fire::Triggers;
use super::state::{Poll, PullSeen, RepoSeen};
use super::{Source, Trigger, MAX_DEPTH};
use crate::readiness::gh::{Failure, GhCall, Runner};
use crate::readiness::poll::Pace;
use crate::readiness::values::Repo;

/// What changed longer ago is recorded and is no event; receipts are kept far longer (`claim::KEEP_DAYS`).
const LOOK_BACK_DAYS: i64 = 7;
/// The pull requests remembered of one repository.
const MAX_SEEN: usize = 300;
const MAX_REVIEWS_SEEN: usize = 50;

#[derive(Deserialize)]
struct Reply {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Option<Repository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    /// The node id: another repository under the same name has another one.
    id: Option<String>,
    pull_requests: Nodes<Pull>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pull {
    number: u32,
    title: String,
    is_draft: bool,
    /// The head branch is in another repository. Not said: it counts as one that is.
    is_cross_repository: Option<bool>,
    head_ref_name: String,
    head_ref_oid: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    author: Option<Actor>,
    author_association: Option<String>,
    labels: Option<Nodes<Label>>,
    status_check_rollup: Option<Rollup>,
    reviews: Option<Nodes<Review>>,
}

#[derive(Deserialize)]
struct Actor {
    #[serde(rename = "__typename")]
    kind: String,
    login: String,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    id: String,
    submitted_at: Option<DateTime<Utc>>,
    author_association: Option<String>,
    author_can_push_to_repository: Option<bool>,
    author: Option<Actor>,
}

/// What one call said of a repository.
pub(super) struct Reading {
    id: String,
    pulls: Vec<Pull>,
}

const OTHER_REPOSITORY: &str = "another repository has this name now, so nothing of it is used: check the name, then switch the trigger off and on";

/// The answer of a call; the error is a fixed sentence.
pub(super) fn parse(text: &str) -> Result<Reading, &'static str> {
    let reply: Reply = serde_json::from_str(text).map_err(|_| "the answer of gh was not understood")?;
    let repository = reply.data.repository.ok_or("the repository was not found")?;
    let id = repository.id.filter(|id| (1..=200).contains(&id.len())).ok_or("the answer did not say which repository it is")?;
    Ok(Reading { id, pulls: repository.pull_requests.nodes })
}

fn is_bot(who: &Option<Actor>) -> bool {
    who.as_ref().is_some_and(|a| a.kind == "Bot")
}

/// Whether GitHub said that who made it belongs to the repository. A field that is missing is a no (triggers.md section 7).
fn belongs(association: &Option<String>) -> bool {
    matches!(association.as_deref(), Some("OWNER" | "MEMBER" | "COLLABORATOR"))
}

/// Whether GitHub said that the reviewer has write access. The association alone does not say it: a member or an invited collaborator can have
/// read access only.
fn may_write(r: &Review) -> bool {
    belongs(&r.author_association) && r.author_can_push_to_repository == Some(true)
}

fn event(repo: &Repo, p: &Pull, what: PrEvent, review: Option<&Review>) -> Event {
    let who = review.map_or(&p.author, |r| &r.author);
    Event::Github {
        repository: repo.shown(),
        number: p.number,
        event: what,
        branch: p.head_ref_name.clone(),
        commit: p.head_ref_oid.clone(),
        review: review.map(|r| r.id.clone()),
        // GitHub shows a deleted account as "ghost".
        author: who.as_ref().map_or_else(|| "ghost".to_string(), |a| a.login.clone()),
        bot: is_bot(who) || is_bot(&p.author),
        draft: p.is_draft,
        fork: p.is_cross_repository != Some(false),
        stranger: !belongs(&p.author_association) || review.is_some_and(|r| !may_write(r)),
        labels: p.labels.iter().flat_map(|l| &l.nodes).map(|l| l.name.clone()).collect(),
        title: p.title.clone(),
    }
}

/// The events of a reading, oldest pull request first, and what is seen after it. No `seen`: the first reading, which has none.
pub(super) fn compare(repo: &Repo, seen: Option<&RepoSeen>, reading: &Reading, now: DateTime<Utc>) -> (Vec<Event>, RepoSeen) {
    let mut after = seen.cloned().unwrap_or_else(|| RepoSeen { id: reading.id.clone(), since: now, pulls: BTreeMap::new() });
    let since = after.since;
    let recent = |t: DateTime<Utc>| seen.is_some() && now - t <= Duration::days(LOOK_BACK_DAYS);
    let mut events = Vec::new();
    for p in reading.pulls.iter().rev() {
        let known = after.pulls.get(&p.number);
        let opened = known.is_none() && p.created_at >= since;
        if opened && recent(p.created_at) {
            events.push(event(repo, p, PrEvent::PrOpened, None));
        }
        if known.is_some_and(|k| k.head != p.head_ref_oid) && recent(p.updated_at) {
            events.push(event(repo, p, PrEvent::PrUpdated, None));
        }
        let failing = p.status_check_rollup.as_ref().is_some_and(|r| matches!(r.state.as_str(), "FAILURE" | "ERROR"));
        let told = known.is_some_and(|k| k.failed.as_ref() == Some(&p.head_ref_oid));
        // One that was not seen and is older than the first reading: when its checks failed is not known, so it is only recorded.
        if failing && !told && (known.is_some() || opened) && recent(p.updated_at) {
            events.push(event(repo, p, PrEvent::ChecksFailed, None));
        }
        let failed = if failing { Some(p.head_ref_oid.clone()) } else { known.and_then(|k| k.failed.clone()) };
        let mut reviews = known.map(|k| k.reviews.clone()).unwrap_or_default();
        for r in p.reviews.iter().flat_map(|r| &r.nodes) {
            let Some(at) = r.submitted_at.filter(|_| !reviews.contains(&r.id)) else { continue };
            if at >= since && recent(at) {
                events.push(event(repo, p, PrEvent::ReviewSubmitted, Some(r)));
            }
            reviews.push(r.id.clone());
        }
        reviews.drain(..reviews.len().saturating_sub(MAX_REVIEWS_SEEN));
        after.pulls.insert(p.number, PullSeen { head: p.head_ref_oid.clone(), failed, reviews, updated: p.updated_at });
    }
    while after.pulls.len() > MAX_SEEN {
        let oldest = after.pulls.iter().min_by_key(|(_, p)| p.updated).map(|(n, _)| *n);
        oldest.and_then(|n| after.pulls.remove(&n));
    }
    (events, after)
}

/// What the readings share over all triggers.
pub struct Github {
    runner: Arc<Runner>,
    pace: Mutex<Pace>,
    /// `<data>/triggers/calls.json`: a restart does not reset the count of the hour.
    file: PathBuf,
    /// When a cause was logged last.
    logged: Mutex<BTreeMap<&'static str, DateTime<Local>>>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Calls {
    call_times: Vec<DateTime<Utc>>,
}

/// Why nothing was read: a fixed sentence for the card and the log, and whether another repository would say the same.
struct NoReading {
    why: &'static str,
    all: bool,
}

impl Github {
    pub fn new(runner: Arc<Runner>, file: PathBuf, now: DateTime<Utc>) -> Self {
        let calls: Calls = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self { runner, pace: Mutex::new(Pace::restored(calls.call_times, now)), file, logged: Default::default() }
    }

    async fn call(&self, call: &GhCall, now: DateTime<Utc>) -> Result<String, NoReading> {
        {
            let mut pace = self.pace.lock().unwrap();
            pace.clamp(now);
            if !pace.room_for(now, 1) {
                return Err(NoReading { why: "KAgent made its 120 calls of this hour: it goes on later", all: true });
            }
            pace.record(now);
            let text = serde_json::to_vec(&Calls { call_times: pace.times() }).unwrap_or_default();
            let folder = self.file.parent().map_or(Ok(()), std::fs::create_dir_all);
            if let Err(e) = folder.and_then(|()| write_with(&self.file, &text, Options::PRIVATE)) {
                tracing::warn!("the times of the calls to GitHub could not be saved: {e}");
            }
        }
        self.runner.run(call).await.map(|out| out.stdout).map_err(|f| {
            let (why, all) = match f.failure {
                Failure::GhMissing => ("gh is not installed or cannot be used, so no repository is read", true),
                Failure::NotLoggedIn => ("gh is not logged in to github.com, so no repository is read: run gh auth login", true),
                Failure::RateLimited => ("GitHub's limit is reached", true),
                Failure::NotFound => ("the repository was not found", false),
                Failure::TooLong => ("gh printed more than KAgent reads", false),
                Failure::TimedOut => ("gh did not answer in time", false),
                Failure::Refused | Failure::Error => ("gh gave an error", false),
            };
            if f.failure == Failure::NotLoggedIn {
                self.pace.lock().unwrap().auth_needed = true;
            }
            NoReading { why, all }
        })
    }

    async fn read(&self, repo: &Repo, now: DateTime<Utc>) -> Result<Reading, NoReading> {
        if self.pace.lock().unwrap().auth_needed {
            self.call(&GhCall::AuthStatus, now).await?;
            self.pace.lock().unwrap().auth_needed = false;
        }
        let text = self.call(&GhCall::Pulls(repo.clone()), now).await?;
        parse(&text).map_err(|why| NoReading { why, all: false })
    }

    /// A line per cause at most once an hour.
    fn log(&self, why: &'static str, now: DateTime<Local>) {
        let mut logged = self.logged.lock().unwrap();
        if logged.get(why).is_none_or(|t| now - *t >= Duration::hours(1)) {
            tracing::warn!("the triggers did not read GitHub: {why}");
            logged.insert(why, now);
        }
    }
}

/// How long until the next reading. `all`: what every repository would answer is tried again after an hour, or at the trigger's own pace when
/// that is slower.
fn wait(poll_minutes: u32, all: bool) -> Duration {
    Duration::minutes(if all { poll_minutes.max(60) } else { poll_minutes }.into())
}

impl Triggers {
    /// `now` is given: a clock read again here is later, and a trigger that is due at once would never be.
    fn due(&self, t: &Trigger, now: DateTime<Local>) -> DateTime<Local> {
        let Source::Github { poll_minutes, .. } = &t.source else { return DateTime::<Utc>::MAX_UTC.into() };
        // A time later than the longest wait is from before the clock was set back: it says nothing.
        self.states.get(&t.id).poll.map(|p| p.again.with_timezone(&Local)).filter(|again| *again <= now + wait(*poll_minutes, true)).unwrap_or(now)
    }

    /// How long nothing has to be done; `None`: no github trigger is on and no event waits, so there is no timer at all.
    pub(super) fn rest(&self) -> Option<std::time::Duration> {
        let now = self.now();
        let on = self.store.list();
        let poll = on.iter().filter(|t| t.polls()).map(|t| (self.due(t, now) - now).to_std().unwrap_or_default()).min();
        let kept = on.iter().any(|t| t.enabled && self.states.get(&t.id).queued.is_some()).then_some(std::time::Duration::from_secs(60));
        // At most ten minutes: after a suspend the clock has moved and a timer has not.
        poll.into_iter().chain(kept).min().map(|d| d.clamp(std::time::Duration::from_secs(1), std::time::Duration::from_secs(600)))
    }

    /// Read the repositories of every trigger that is due, each once, and handle what changed.
    pub(super) async fn poll(&self, gh: &Github) {
        let now = self.now();
        let due: Vec<Trigger> = self.store.list().into_iter().filter(|t| t.polls() && self.due(t, now) <= now).collect();
        let mut read: BTreeMap<String, Result<Reading, &'static str>> = BTreeMap::new();
        let mut stopped: Option<&'static str> = None;
        for t in due {
            let Source::Github { repositories, poll_minutes, .. } = &t.source else { continue };
            let (mut problem, mut all) = (None, false);
            for repo in repositories {
                let name = repo.shown().to_ascii_lowercase();
                if let (None, false) = (stopped, read.contains_key(&name)) {
                    let answer = gh.read(repo, now.with_timezone(&Utc)).await;
                    if let Err(no) = &answer {
                        gh.log(no.why, now);
                        stopped = no.all.then_some(no.why);
                    }
                    read.insert(name.clone(), answer.map_err(|no| no.why));
                }
                match read.get(&name) {
                    Some(Ok(reading)) => {
                        if let Err(why) = self.reading(&t, repo, &name, reading, now).await {
                            problem = Some(format!("{}: {why}", repo.shown()));
                        }
                    }
                    Some(Err(why)) => problem = Some(format!("{}: {why}", repo.shown())),
                    None => {}
                }
                if let Some(why) = stopped {
                    (problem, all) = (Some(why.to_string()), true);
                    break;
                }
            }
            if self.same(&t) {
                self.states.change(&t.id, |s| s.poll = Some(Poll { again: (now + wait(*poll_minutes, all)).to_utc(), problem }));
            }
        }
    }

    /// The trigger is still what the reading was made for: not switched off, deleted or given another source meanwhile.
    fn same(&self, t: &Trigger) -> bool {
        self.store.get(&t.id).is_ok_and(|now| now.enabled && now.source == t.source)
    }

    /// The depth of the run whose push made the event, a review by its pull request's branch too: else the runs of a trigger could start each
    /// other through GitHub for ever (triggers.md section 5). A run that is not here counts as the end of a chain.
    fn cause(&self, event: &Event) -> u32 {
        match event {
            Event::Github { branch, commit, .. } => self.starter.pushed_by(branch, commit).unwrap_or(MAX_DEPTH),
            Event::Run { .. } => 0,
        }
    }

    /// The events first, then what was seen: a crash between repeats the events, and their receipts start nothing twice. An error: it is not
    /// the repository that was read first, and nothing of the answer is used.
    async fn reading(&self, t: &Trigger, repo: &Repo, name: &str, reading: &Reading, now: DateTime<Local>) -> Result<(), &'static str> {
        let at = now.with_timezone(&Utc);
        let state = self.states.get(&t.id);
        let before = state.seen.get(name);
        if before.is_some_and(|b| b.id != reading.id) {
            return Err(OTHER_REPOSITORY);
        }
        let (events, seen) = compare(repo, before, reading, at);
        for event in &events {
            self.handle(&t.id, event, self.cause(event)).await;
        }
        if self.same(t) {
            self.states.change(&t.id, |s| {
                s.seen.insert(name.to_string(), seen);
                s.polled_at = Some(at);
            });
        }
        Ok(())
    }

    /// The loop of the readings and of the kept events. It sleeps without a timer while there is nothing to wait for.
    pub fn follow_github(self: &Arc<Self>, runner: Arc<Runner>) {
        let (me, gh) = (self.clone(), Github::new(runner, self.calls.clone(), self.now().to_utc()));
        tokio::spawn(async move {
            loop {
                match me.rest() {
                    Some(d) => {
                        let _ = tokio::time::timeout(d, me.wake.notified()).await;
                    }
                    None => me.wake.notified().await,
                }
                me.poll(&gh).await;
                for t in me.store.list() {
                    me.retry_kept(&t.id).await;
                }
            }
        });
    }
}
