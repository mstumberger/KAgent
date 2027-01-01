//! One research from its start to its report in the conversation.

use std::sync::{Arc, Mutex};

use chrono::Utc;
use kagent_core::model::{current_source, CALL_PROJECT, CALL_SOURCE};
use kagent_core::protocol::{Message, Via};
use kagent_core::research::report::{line, Gathered};
use kagent_core::research::{run, write_found, Job, Outcome, State, Step, Tools};

use super::store::{By, Record};
use super::web::DaemonWeb;
use super::{conflict, ended, NoStart, Plan, Research, Slot};
use crate::web::fetch::UNTRUSTED;

/// The report in the conversation; the whole one is in its file.
const MESSAGE_CHARS: usize = 24_000;

impl Research {
    /// Starts what `plan` checked. The id of the job.
    pub async fn start(self: &Arc<Self>, session: &str, plan: Plan, by: By) -> Result<Record, NoStart> {
        let id = format!("rs_{}", uuid::Uuid::new_v4().simple());
        let slot = self.slot(session, &id)?;
        let record = Record {
            id,
            session: session.into(),
            by,
            question: plan.question.clone(),
            depth: plan.depth,
            sites: plan.sites.clone(),
            without: plan.without.clone(),
            max_cost: plan.max_cost,
            currency: plan.currency.clone(),
            model: plan.models.main.clone(),
            reader: plan.models.reader.clone(),
            priced: plan.priced,
            state: State::Running,
            step: Step::Plan,
            searches: 0,
            pages: 0,
            claims: 0,
            micro: 0,
            started_at: Utc::now(),
            ended_at: None,
            error: None,
            found: Gathered { question: plan.question.clone(), ..Default::default() },
            report: None,
            delivered: false,
        };
        self.store.create(&record).map_err(|e| conflict(format!("the research could not be saved: {e}")))?;
        self.go(slot, plan, record.clone(), None);
        Ok(record)
    }

    /// Writes the report of an interrupted research from what it had found.
    pub async fn write(self: &Arc<Self>, session: &str, id: &str) -> Result<Record, NoStart> {
        let mut record = self.store.load(session, id).ok_or(NoStart::Gone)?;
        if record.state != State::Interrupted {
            return Err(conflict("only an interrupted research is written later"));
        }
        let left = (record.max_cost - record.micro).max(1);
        let ask = super::Ask { question: record.question.clone(), depth: Some(record.depth), sites: record.sites.clone(), without: record.without.clone(), max_cost: Some(left) };
        let plan = self.plan(session, &ask, None).await?;
        let slot = self.slot(session, id)?;
        (record.state, record.step, record.ended_at) = (State::Running, Step::Write, None);
        record.model = plan.models.main.clone();
        self.store.save(&record).map_err(|e| conflict(format!("the research could not be saved: {e}")))?;
        let found = record.found.clone();
        self.go(slot, plan, record.clone(), Some(found));
        Ok(record)
    }

    fn go(self: &Arc<Self>, slot: Slot, plan: Plan, record: Record, found: Option<Gathered>) {
        self.tell(&record);
        let (this, source) = (self.clone(), current_source());
        tokio::spawn(async move {
            let (project, before) = (plan.project.clone(), record.micro);
            let kept = Arc::new(Mutex::new(record));
            let work = this.clone().work(plan, slot.stops.clone(), kept.clone(), found);
            // In a task of its own: whatever goes wrong inside, the job gets an end.
            let outcome = tokio::spawn(CALL_PROJECT.scope(project, CALL_SOURCE.scope(source, work))).await;
            let record = {
                let mut r = kept.lock().unwrap();
                let outcome = outcome.inspect_err(|e| tracing::warn!("research {}: {e}", r.id)).ok();
                settle(&mut r, outcome, before);
                r.clone()
            };
            this.save(&record);
            drop(slot);
            this.tell(&record);
            this.deliver(record).await;
        });
    }

    async fn work(self: Arc<Self>, plan: Plan, stops: kagent_core::research::Stops, kept: Arc<Mutex<Record>>, found: Option<Gathered>) -> Outcome {
        let (id, before) = {
            let r = kept.lock().unwrap();
            (r.session.clone(), r.micro)
        };
        let (on_step, on_found) = ((self.clone(), kept.clone()), (self.clone(), kept));
        let tools = Tools {
            model: self.deps.model.clone(),
            web: Arc::new(DaemonWeb(self.deps.web.clone())),
            spend: Some(self.deps.spend.clone()),
            redact: self.deps.redact.clone(),
            progress: Arc::new(move |p| {
                let now = {
                    let mut r = on_step.1.lock().unwrap();
                    (r.step, r.searches, r.pages, r.claims, r.micro) = (p.step, r.searches.max(p.searches), p.pages_read, p.claims, before + p.micro);
                    r.clone()
                };
                // Saved too: a window that opens now reads the file.
                on_step.0.save(&now);
                on_step.0.tell(&now);
            }),
            found: Arc::new(move |g| {
                let now = {
                    let mut r = on_found.1.lock().unwrap();
                    r.found = g.clone();
                    r.clone()
                };
                on_found.0.save(&now);
            }),
        };
        let job = Job { question: plan.question, depth: plan.depth, sites: plan.rules, max_cost: Some(plan.max_cost), conversation: id };
        match found {
            Some(found) => write_found(&job, &plan.models, &tools, &stops, found).await,
            None => run(&job, &plan.models, &tools, &stops).await,
        }
    }

    /// Puts the report into the conversation when no turn runs there. It starts none: the agent, which has tools, reads it only when the
    /// owner writes next (research.md section 5, rule 4).
    async fn deliver(&self, mut record: Record) {
        let Some(report) = record.report.as_ref().filter(|_| !record.delivered) else { return };
        let agent = &self.deps.agent;
        while agent.is_running(&record.session).await {
            let _ = agent.wait_idle(&record.session).await;
        }
        // A deleted conversation is not made again by a line stored in it.
        if self.store.load(&record.session, &record.id).is_none() || agent.store().meta(&record.session).await.is_err() {
            return;
        }
        let whole = report.markdown();
        let shown: String = whole.chars().take(MESSAGE_CHARS).collect();
        let more = if shown.len() < whole.len() { "\n\n[the rest is in the report's window]" } else { "" };
        let text = format!("{UNTRUSTED}\nThe report of the research {} (\"{}\"):\n\n{shown}{more}", record.id, line(&record.question, 200));
        match agent.append_external(&record.session, vec![Message::user(text).with_via(Via::Agent)]).await {
            Ok(()) => {
                record.delivered = true;
                self.save(&record);
            }
            Err(e) => tracing::warn!("research {}: its report did not reach the conversation: {e:#}", record.id),
        }
    }

    /// At the start of the daemon: what ran when it stopped is interrupted, and a report that did not reach its conversation goes there.
    pub fn recover(self: &Arc<Self>) {
        for mut record in self.store.sessions().iter().flat_map(|s| self.store.list(s)) {
            if !ended(record.state) {
                (record.state, record.ended_at) = (State::Interrupted, Some(Utc::now()));
                self.save(&record);
            } else if record.report.is_some() && !record.delivered {
                let this = self.clone();
                tokio::spawn(async move { this.deliver(record).await });
            }
        }
    }
}

/// The end of a job in its record.
fn settle(r: &mut Record, outcome: Option<Outcome>, before: i64) {
    r.ended_at = Some(Utc::now());
    let Some(o) = outcome else {
        (r.state, r.error) = (State::Failed, Some("something went wrong inside KAgent (its log says what)".into()));
        return;
    };
    r.micro = before + o.progress.micro;
    match o.report {
        Some(report) => {
            r.state = if o.ended_by.is_some() { State::Partial } else { State::Done };
            (r.report, r.found) = (Some(report), Gathered::default());
        }
        None => (r.state, r.error) = (State::Failed, Some("stopped before a report was written".into())),
    }
}
