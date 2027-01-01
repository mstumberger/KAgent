//! What outlives a daemon that stops: the findings after every page, and the report's file.

use super::super::report::{Claim, Gathered, Report};
use super::*;

#[tokio::test(start_paused = true)]
async fn what_was_found_is_told_after_every_page_and_a_report_can_be_written_from_it() {
    let rig = Rig::new(usual, web(4));
    rig.run().await;
    let found = rig.found.lock().unwrap().clone();
    assert_eq!(found.iter().map(|g| (g.sources.len(), g.claims.len())).collect::<Vec<_>>(), [(1, 1), (2, 2), (3, 3), (4, 4)]);
    // A daemon that stopped after the second page: the file it left, with a claim that names no page.
    let mut kept: Gathered = serde_json::from_value(serde_json::to_value(&found[1]).unwrap()).unwrap();
    assert_eq!(kept, found[1]);
    kept.claims.push(Claim { source: 9, ..kept.claims[0].clone() });
    let later = Rig::new(usual, FakeWeb::default());
    let o = write_found(&later.job, &later.models, &later.tools(), &later.stops, kept).await;
    let r = o.report.as_ref().unwrap();
    assert_eq!((r.answer.len(), r.sources.len(), r.claims.len(), o.progress.pages_read), (1, 2, 2, 2));
    assert!(open(&o).contains("Ended early: KAgent was stopped"), "{}", open(&o));
    let steps: Vec<&str> = later.model.asked.lock().unwrap().iter().map(|(s, _)| *s).collect();
    assert_eq!((steps, later.web.searched.lock().unwrap().len(), later.web.read.lock().unwrap().len()), (vec!["write"], 0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_report_read_from_its_file_keeps_its_marks() {
    let rig = Rig::new(
        |step, r| match step {
            "write" => json!({"answer": [{"text": "It opened in 1999.", "claims": [1], "notInSource": []}], "findings": []}).to_string(),
            _ => usual(step, r),
        },
        web(1),
    );
    let report = rig.run().await.report.unwrap();
    assert_eq!(report.answer[0].not_in_source, ["1999"], "what the model says about it does not count");
    let read: Report = serde_json::from_value(serde_json::to_value(&report).unwrap()).unwrap();
    assert_eq!(read, report);
}

/// The daemon runs a research in a task of its own.
#[tokio::test(start_paused = true)]
async fn a_research_runs_in_a_task() {
    let rig = Rig::new(usual, web(2));
    let (job, models, tools, stops) = (rig.job.clone(), rig.models.clone(), rig.tools(), rig.stops.clone());
    let o = tokio::spawn(async move { run(&job, &models, &tools, &stops).await }).await.unwrap();
    assert_eq!(o.progress.pages_read, 2);
}
