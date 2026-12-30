//! The steps of a research, in their order (research.md section 2). Everything runs inside the caller's task, so the source and the project the
//! caller set for its model requests hold for all of them.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use futures::StreamExt;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, Semaphore};
use tokio::time::Instant;

use super::ask::{self, Blocks, Prompt};
use super::limits::{Purse, Why};
use super::quote::Finder;
use super::report::{finish, has_address, line, Claim, Draft, Gathered, Point, Report, Section, Source};
use super::shapes::*;
use super::sites::{addresses_in, host_of, key_of, site_of};
use super::{Job, Limits, Models, Outcome, Progress, Step, Stops, Tools};
use crate::model::{ModelOptions, ModelRequest};
use crate::protocol::Message;

/// At most this much of a page is read, whatever the model's window holds.
const PAGE_CHARS: usize = 60_000;
const PAGES_AT_ONCE: usize = 3;
const CLAIMS_PER_PAGE: usize = 8;
/// One model request, and one page.
const ASK_TIME: Duration = Duration::from_secs(300);
const PAGE_TIME: Duration = Duration::from_secs(60);
const ANSWER_TOKENS: u64 = 2048;
const REPORT_TOKENS: u64 = 8192;

/// Why a request gave no answer.
enum NoAnswer {
    Limit(Why),
    /// A sentence for the report.
    Failed(String),
}

/// What one page gave.
struct PageRead {
    source: Source,
    claims: Vec<Claim>,
    lost: usize,
}

struct Run<'a> {
    job: &'a Job,
    models: &'a Models,
    tools: &'a Tools,
    stops: &'a Stops,
    limits: Limits,
    purse: Purse,
    question: String,
    progress: Mutex<Progress>,
    /// Pages asked for, by key: none is read twice.
    seen: HashSet<String>,
    per_site: HashMap<String, usize>,
    pages_asked: usize,
    /// Results a limit left out, by key.
    left_out: HashSet<String>,
    got: Gathered,
    ended_by: Option<Why>,
}

/// Runs a research to its end. There is a report whatever happened, unless `Stops::all` ended it.
pub async fn run(job: &Job, models: &Models, tools: &Tools, stops: &Stops) -> Outcome {
    let question = (tools.redact)(job.question.trim());
    let mut run = Run {
        limits: job.depth.limits(),
        purse: Purse::new(job, tools.spend.clone()),
        got: Gathered { question: question.clone(), ..Default::default() },
        question,
        progress: Mutex::default(),
        seen: HashSet::new(),
        per_site: HashMap::new(),
        pages_asked: 0,
        left_out: HashSet::new(),
        ended_by: None,
        job,
        models,
        tools,
        stops,
    };
    let report = tokio::select! {
        biased;
        _ = stops.all.cancelled() => None,
        report = run.all() => Some(report),
    };
    let mut progress = run.progress.lock().unwrap().clone();
    progress.micro = run.purse.spent();
    Outcome { report, ended_by: run.ended_by.or((stops.all.is_cancelled()).then_some(Why::Stopped)), progress }
}

impl Run<'_> {
    async fn all(&mut self) -> Report {
        if let Err(why) = self.gather().await {
            self.ended_by = Some(why);
            self.got.notes.push(why.sentence().into());
        }
        if !self.left_out.is_empty() {
            self.got.notes.push(format!("{} more search results were not read: the limits of this research were reached.", self.left_out.len()));
        }
        self.at(Step::Write, |_| {});
        self.write().await
    }

    async fn gather(&mut self) -> Result<(), Why> {
        let queries = self.plan().await?;
        self.round(queries, true).await?;
        let more = self.gaps().await?;
        if !more.is_empty() {
            self.round(more.into_iter().map(|q| vec![q]).collect(), false).await?;
        }
        Ok(())
    }

    fn at(&self, step: Step, change: impl FnOnce(&mut Progress)) {
        let now = {
            let mut p = self.progress.lock().unwrap();
            p.step = step;
            change(&mut p);
            p.micro = self.purse.spent();
            p.clone()
        };
        (self.tools.progress)(&now);
    }

    // ------------------------------------------------------------ the model

    /// One request without tools. While gathering, Stop and the time end it.
    async fn ask_once(&self, model: &str, prompt: &Prompt, for_report: bool) -> Result<String, NoAnswer> {
        let until = if for_report { self.purse.write_until } else { self.purse.gather_until };
        if !for_report && self.stops.gather.is_cancelled() {
            return Err(NoAnswer::Limit(Why::Stopped));
        }
        if Instant::now() >= until {
            return Err(NoAnswer::Limit(Why::Time));
        }
        let hold = self.purse.hold(model, prompt.tokens(), for_report).map_err(NoAnswer::Limit)?;
        let thinks = if model == self.models.main { self.models.main_thinks } else { self.models.reader_thinks };
        let options = ModelOptions { max_output_tokens: (!thinks).then_some(prompt.max_output_tokens), response_schema: Some(prompt.schema.clone()), ..Default::default() };
        let request = ModelRequest { model_ref: model.into(), system: prompt.system.clone(), messages: vec![Message::user(prompt.user.clone())], tools: Vec::new(), options, layout: Default::default() };
        let cancel = self.stops.all.child_token();
        let _end = cancel.clone().drop_guard();
        // Nobody watches the words come: the receiver is dropped at once.
        let (deltas, _) = mpsc::unbounded_channel();
        let answer = tokio::select! {
            biased;
            _ = self.stops.gather.cancelled(), if !for_report => return Err(NoAnswer::Limit(Why::Stopped)),
            _ = tokio::time::sleep_until(until) => return Err(NoAnswer::Limit(Why::Time)),
            _ = tokio::time::sleep(ASK_TIME) => return Err(NoAnswer::Failed("the model did not answer in time".into())),
            answer = self.tools.model.complete(request, deltas, cancel) => answer,
        };
        // The provider's own words stay in the log: they can be long and name an account.
        let answer = answer.map_err(|e| {
            tracing::warn!("research: a model request failed: {e:#}");
            NoAnswer::Failed("the model request failed".into())
        })?;
        hold.settle(model, &answer.usage);
        Ok(answer.text)
    }

    /// The answer in its shape; asked once more when it has another.
    async fn ask<T: DeserializeOwned>(&self, model: &str, mut prompt: Prompt, for_report: bool) -> Result<T, NoAnswer> {
        let first = self.ask_once(model, &prompt, for_report).await?;
        if let Some(value) = ask::read(&first) {
            return Ok(value);
        }
        prompt.system.push_str("\n\nYour last answer was not this JSON. Answer with the JSON value alone.");
        ask::read(&self.ask_once(model, &prompt, for_report).await?).ok_or_else(|| NoAnswer::Failed("the model gave no usable answer".into()))
    }

    /// Queries as they leave the machine: one line, no secret, each once.
    fn clean(&self, queries: impl IntoIterator<Item = String>, max: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for q in queries {
            let q = line(&(self.tools.redact)(&q), 200);
            if !q.is_empty() && !out.contains(&q) && out.len() < max {
                out.push(q);
            }
        }
        out
    }

    // ------------------------------------------------------------ the steps

    /// Step 1. The queries of each sub-question. Without a usable plan the question itself is the only one.
    async fn plan(&mut self) -> Result<Vec<Vec<String>>, Why> {
        self.at(Step::Plan, |_| {});
        let prompt = Blocks::default().add("question", &self.question).prompt(PLAN, plan_shape(), ANSWER_TOKENS);
        let plan = match self.ask::<Plan>(&self.models.main, prompt, false).await {
            Ok(plan) => plan.sub_questions,
            Err(NoAnswer::Limit(why)) => return Err(why),
            Err(NoAnswer::Failed(e)) => {
                self.got.notes.push(format!("The question was not split into parts: {e}."));
                Vec::new()
            }
        };
        let mut queries = Vec::new();
        for part in plan.into_iter().take(6) {
            let question = line(&(self.tools.redact)(&part.question), 300);
            let own = self.clean(part.queries, 3);
            if !question.is_empty() && !own.is_empty() {
                self.got.sub_questions.push(question);
                queries.push(own);
            }
        }
        if queries.is_empty() {
            self.got.sub_questions.push(line(&self.question, 300));
            queries.push(self.clean([self.question.clone()], 1));
        }
        Ok(queries)
    }

    /// Steps 2 to 5, for groups of queries: the first of every group before the second of any.
    async fn round(&mut self, groups: Vec<Vec<String>>, first: bool) -> Result<(), Why> {
        let mut lists: Vec<Vec<String>> = Vec::new();
        if first {
            lists.push(addresses_in(&self.question));
        }
        let own_lists = lists.len();
        lists.resize(own_lists + groups.len(), Vec::new());
        let longest = groups.iter().map(Vec::len).max().unwrap_or(0);
        // The second round has what the first left, so the first leaves it a part.
        let searches = if first { self.limits.searches - self.limits.searches / 4 } else { self.limits.searches };
        for (group, query) in (0..longest).flat_map(|n| groups.iter().enumerate().filter_map(move |(g, qs)| qs.get(n).map(|q| (g, q)))) {
            if self.progress.lock().unwrap().searches >= searches {
                break;
            }
            self.at(Step::Search, |p| p.searches += 1);
            match self.while_gathering(self.tools.web.search(query)).await? {
                Ok(found) => lists[own_lists + group].extend(found.into_iter().map(|f| f.url)),
                Err(e) => self.got.notes.push(format!("A search failed: {}.", line(&e, 200))),
            }
        }
        let pages = if first { self.limits.pages - self.limits.pages / 4 } else { self.limits.pages };
        let chosen = self.choose(lists, pages);
        self.read_all(chosen).await
    }

    /// `work`, unless Stop or the end of the time comes first.
    async fn while_gathering<T>(&self, work: impl std::future::Future<Output = T>) -> Result<T, Why> {
        tokio::select! {
            biased;
            _ = self.stops.gather.cancelled() => Err(Why::Stopped),
            _ = tokio::time::sleep_until(self.purse.gather_until) => Err(Why::Time),
            done = work => Ok(done),
        }
    }

    /// Step 3: by rank, one list after the other, until `pages` pages were asked for in all.
    fn choose(&mut self, lists: Vec<Vec<String>>, pages: usize) -> Vec<String> {
        let mut chosen = Vec::new();
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
        for url in (0..longest).flat_map(|n| lists.iter().filter_map(move |l| l.get(n))) {
            let (Some(key), Some(host)) = (key_of(url), host_of(url)) else { continue };
            if self.seen.contains(&key) || !self.job.sites.allows(url) {
                continue;
            }
            let of_site = self.per_site.entry(site_of(&host)).or_default();
            if self.pages_asked >= pages || *of_site >= self.limits.pages_per_site {
                self.left_out.insert(key);
                continue;
            }
            *of_site += 1;
            self.pages_asked += 1;
            self.left_out.remove(&key);
            self.seen.insert(key);
            chosen.push(url.clone());
        }
        chosen
    }

    /// Steps 4 and 5 for the chosen pages, three at a time and never two of one site.
    async fn read_all(&mut self, urls: Vec<String>) -> Result<(), Why> {
        let sites: HashMap<String, Semaphore> = urls.iter().filter_map(|u| host_of(u)).map(|h| (site_of(&h), Semaphore::new(1))).collect();
        let asking = Semaphore::new(self.models.at_once.max(1));
        let (this, sites, asking) = (&*self, &sites, &asking);
        let work = urls.iter().enumerate().map(|(i, url)| async move { (i, this.read(url, sites, asking).await) });
        let mut done: Vec<_> = futures::stream::iter(work).buffer_unordered(PAGES_AT_ONCE).collect().await;
        done.sort_by_key(|(i, _)| *i);
        let mut ended = None;
        for (i, page) in done {
            match page {
                Ok(page) => {
                    let at = self.got.sources.len();
                    self.got.lost_quotes += page.lost;
                    self.got.claims.extend(page.claims.into_iter().map(|c| Claim { source: at, ..c }));
                    self.got.sources.push(page.source);
                }
                Err(NoAnswer::Limit(why)) => ended = ended.or(Some(why)),
                Err(NoAnswer::Failed(e)) => self.got.notes.push(format!("Not read: {} ({}).", host_of(&urls[i]).unwrap_or_default(), line(&e, 200))),
            }
        }
        ended.map_or(Ok(()), Err)
    }

    async fn read(&self, url: &str, sites: &HashMap<String, Semaphore>, asking: &Semaphore) -> Result<PageRead, NoAnswer> {
        let host = host_of(url).unwrap_or_default();
        let page = {
            let _one = match sites.get(&site_of(&host)) {
                Some(site) => site.acquire().await.ok(),
                None => None,
            };
            let page = tokio::time::timeout(PAGE_TIME, self.tools.web.page(url, &self.job.sites));
            self.while_gathering(page).await.map_err(NoAnswer::Limit)?.unwrap_or_else(|_| Err("it did not answer in time".into())).map_err(NoAnswer::Failed)?
        };
        // The way there is checked by `Web`; where it ended is checked here too.
        let Some(host) = host_of(&page.url).filter(|_| self.job.sites.allows(&page.url)) else {
            return Err(NoAnswer::Failed("it leads to a site that is left out".into()));
        };
        let max = PAGE_CHARS.min(self.models.page_chars);
        let end = page.text.char_indices().nth(max).map_or(page.text.len(), |(at, _)| at);
        let text = &page.text[..end];
        if text.trim().is_empty() {
            return Err(NoAnswer::Failed("it holds no text".into()));
        }
        let prompt = Blocks::default().add("question", &self.question).add("sub-questions", &self.numbered()).add("page", &format!("{}\n\n{text}", line(&page.title, 300))).prompt(READ, read_shape(), ANSWER_TOKENS);
        let answer = {
            let _turn = self.while_gathering(asking.acquire()).await.map_err(NoAnswer::Limit)?;
            self.ask::<Read>(&self.models.reader, prompt, false).await?
        };
        let (finder, mut claims, mut lost) = (Finder::new(text), Vec::new(), 0);
        for c in answer.claims.into_iter().take(CLAIMS_PER_PAGE) {
            // A quote with an address in it would put a link of the page's choice into the report.
            let quote = finder.find(&c.quote).filter(|q| !q.split_whitespace().any(has_address));
            let claim = line(&(self.tools.redact)(&c.claim), 600);
            match quote {
                Some(quote) if (1..=self.got.sub_questions.len()).contains(&c.sub_question) && !claim.is_empty() => claims.push(Claim { source: 0, sub_question: c.sub_question - 1, text: claim, quote }),
                _ => lost += 1,
            }
        }
        self.at(Step::Read, |p| {
            p.pages_read += 1;
            p.claims += claims.len();
        });
        let sha256 = Sha256::digest(page.text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        Ok(PageRead { source: Source { url: page.url, host, title: line(&page.title, 300), read_at: chrono::Utc::now(), sha256, cut: end < page.text.len() }, claims, lost })
    }

    fn numbered(&self) -> String {
        self.got.sub_questions.iter().enumerate().map(|(i, q)| format!("{}. {q}\n", i + 1)).collect()
    }

    fn claims(&self) -> String {
        self.got.claims.iter().enumerate().map(|(i, c)| format!("[{}] sub-question {}, site {}: {} | quote: {}\n", i + 1, c.sub_question + 1, self.got.sources[c.source].host, c.text, line(&c.quote, 400))).collect()
    }

    /// Step 6. A model that fails here leaves no gap named: the research goes on with what it has.
    async fn gaps(&mut self) -> Result<Vec<String>, Why> {
        let prompt = Blocks::default().add("question", &self.question).add("sub-questions", &self.numbered()).add("claims", &self.claims()).prompt(GAPS, gaps_shape(), ANSWER_TOKENS);
        match self.ask::<Gaps>(&self.models.main, prompt, false).await {
            Ok(gaps) => Ok(self.clean(gaps.queries, 4)),
            Err(NoAnswer::Limit(why)) => Err(why),
            Err(NoAnswer::Failed(_)) => Ok(Vec::new()),
        }
    }

    /// Steps 7 and 8. When the model cannot write it, the report lists the claims as they were found.
    async fn write(&mut self) -> Report {
        if self.got.claims.is_empty() {
            self.got.notes.push("No statement with a quote was found, so there is no answer.".into());
            return finish(Draft::default(), std::mem::take(&mut self.got));
        }
        let prompt = Blocks::default().add("question", &self.question).add("sub-questions", &self.numbered()).add("claims", &self.claims()).prompt(WRITE, report_shape(), REPORT_TOKENS);
        let draft = match self.ask::<Draft>(&self.models.main, prompt, true).await {
            Ok(draft) => draft,
            Err(e) => {
                let why = match e {
                    NoAnswer::Limit(why) => why.sentence().trim_start_matches("Ended early: ").trim_end_matches('.').to_string(),
                    NoAnswer::Failed(e) => e,
                };
                self.got.notes.push(format!("The report was not written, the claims are listed as they were found: {why}."));
                self.listed()
            }
        };
        let mut report = finish(draft, std::mem::take(&mut self.got));
        for p in report.answer.iter_mut().chain(report.findings.iter_mut().flat_map(|s| &mut s.points)).chain(&mut report.disagree) {
            p.text = (self.tools.redact)(&p.text);
        }
        report
    }

    fn listed(&self) -> Draft {
        let section = |(i, q): (usize, &String)| {
            let points: Vec<Point> = self.got.claims.iter().enumerate().filter(|(_, c)| c.sub_question == i).map(|(n, c)| Point { text: c.text.clone(), claims: vec![n + 1], ..Default::default() }).collect();
            Section { title: q.clone(), points }
        };
        Draft { findings: self.got.sub_questions.iter().enumerate().map(section).collect(), ..Default::default() }
    }
}
