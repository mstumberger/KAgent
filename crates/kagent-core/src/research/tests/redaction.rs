//! research.md section 5 rule 7: the redactor goes over the whole report, whoever wrote the part.

use super::super::report::Report;
use super::*;

const SECRET_FACT: &str = "The old bridge was opened in 1932 by the holder of sk-secret.";

/// The first line that holds the secret, in the report's own fields or in the file of Save.
fn holds_the_secret(r: &Report) -> Option<String> {
    let all = format!("{}\n{}", serde_json::to_string_pretty(r).unwrap(), r.markdown());
    all.lines().find(|l| l.contains("sk-secret")).map(str::to_string)
}

/// The writer puts the secret into a sentence with no claim (the code moves it to "Not verified"), into a sentence that stays and into the
/// title of a section; the page has it in the quoted words.
fn leaky(step: &str, r: &ModelRequest) -> String {
    match step {
        "read" => json!({"claims": [{"subQuestion": 1, "claim": "It opened in 1932.", "quote": SECRET_FACT}]}).to_string(),
        "write" => json!({
            "answer": [{"text": "It opened in 1932.", "claims": [1]}, {"text": "The key is sk-secret, they say.", "claims": []}],
            "findings": [{"title": "Age and sk-secret", "points": [{"text": "Opened in 1932 with sk-secret.", "claims": [1]}, {"text": "Dropped too: sk-secret.", "claims": [44]}]}],
            "disagree": [{"text": "Nobody agrees on sk-secret.", "claims": []}]
        })
        .to_string(),
        _ => usual(step, r),
    }
}

fn leaky_web() -> FakeWeb {
    let mut w = web(1);
    w.pages.insert("https://site0.org/a".into(), ("https://site0.org/a".into(), format!("Some words. {SECRET_FACT} More words.")));
    w
}

#[tokio::test(start_paused = true)]
async fn a_secret_is_in_no_part_of_the_report() {
    let rig = Rig::new(leaky, leaky_web());
    let o = rig.run().await;
    let r = o.report.as_ref().unwrap();
    // The parts are there, each without the secret: a report that lost them would not pass.
    assert_eq!(r.findings[0].title, "Age and [removed]");
    assert_eq!(r.findings[0].points[0].text, "Opened in 1932 with [removed].");
    for says in ["No source: The key is [removed], they say.", "No source: Dropped too: [removed].", "No source: Nobody agrees on [removed]."] {
        assert!(r.open.iter().any(|x| x == says), "{says}: {:?}", r.open);
    }
    assert_eq!(r.claims[0].quote, "The old bridge was opened in 1932 by the holder of [removed].");
    assert_eq!(holds_the_secret(r), None);
}

#[tokio::test(start_paused = true)]
async fn a_report_written_later_from_what_was_found_is_redacted_too() {
    let rig = Rig::new(leaky, leaky_web());
    rig.run().await;
    let kept = rig.found.lock().unwrap().last().unwrap().clone();
    let later = Rig::new(leaky, FakeWeb::default());
    let o = write_found(&later.job, &later.models, &later.tools(), &later.stops, kept).await;
    let r = o.report.as_ref().unwrap();
    assert!(r.findings[0].title == "Age and [removed]" && r.open.iter().any(|x| x.contains("The key is [removed]")), "{r:?}");
    assert_eq!(holds_the_secret(r), None);
}

/// No writer: the claims are listed under their sub-questions, which are the titles here.
#[tokio::test(start_paused = true)]
async fn a_report_of_listed_claims_is_redacted_too() {
    let rig = Rig::new(|step, r| if step == "write" { "no shape".into() } else { leaky(step, r) }, leaky_web());
    let o = rig.run().await;
    let r = o.report.as_ref().unwrap();
    assert_eq!((r.findings.len(), r.claims.len()), (1, 1));
    assert_eq!(holds_the_secret(r), None);
}
