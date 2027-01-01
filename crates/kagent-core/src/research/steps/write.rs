//! The last two steps of a research: the report is written and finished; also later, from what a cut-off run had found.

use super::super::report::{finish, Draft, Gathered, Point, Report, Section};
use super::super::shapes::{report_shape, WRITE};
use super::super::{Job, Models, Outcome, Step, Stops, Tools};
use super::{Blocks, NoAnswer, Run};

const REPORT_TOKENS: u64 = 8192;

/// Writes the report from what an earlier run had found (research.md section 7). Nothing is searched or read.
pub async fn write_found(job: &Job, models: &Models, tools: &Tools, stops: &Stops, mut found: Gathered) -> Outcome {
    // It comes from a file: a claim that names no page or no sub-question is none.
    found.claims.retain(|c| c.source < found.sources.len() && c.sub_question < found.sub_questions.len());
    let mut run = Run::new(job, models, tools, stops, found);
    run.got.notes.push("Ended early: KAgent was stopped while it ran, so not everything was read.".into());
    {
        let mut p = run.progress.lock().unwrap();
        (p.pages_read, p.claims) = (run.got.sources.len(), run.got.claims.len());
    }
    let report = tokio::select! {
        biased;
        _ = stops.all.cancelled() => None,
        report = run.written() => Some(report),
    };
    run.ended(report)
}

impl Run<'_> {
    pub(super) async fn written(&mut self) -> Report {
        self.at(Step::Write, |_| {});
        self.write().await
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
