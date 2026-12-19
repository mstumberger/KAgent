//! The last points of review 3 of media jobs: the store moves a job only along the table of moves, the provider's words carry no angle
//! bracket, and a conversation whose origin cannot be read gets no paid job. Fakes only.

use super::jobs::provider_words;
use super::tests_jobs::jrig;
use crate::usage::media_jobs::{JobSet, MOVES};

#[tokio::test]
async fn the_store_moves_a_job_only_along_the_table() {
    let r = jrig().await;
    let row = r.start().await;
    let c = &r.media.usage.counters;
    // Open, but not a move: a running job is never `done` without its download, never back to `submitting`.
    for (from, to) in [("running", "done"), ("running", "submitting"), ("running", "paid_not_stored_x")] {
        assert!(!MOVES.contains(&(from, to)));
        assert!(!c.job_move(&row.id, from, to, &JobSet::default(), 0), "{from} -> {to}");
    }
    assert_eq!(r.job(&row.id).state, "running");
    assert!(MOVES.iter().all(|(from, _)| ["submitting", "running", "downloading"].contains(from)), "every `from` is open");
    assert!(c.job_move(&row.id, "running", "downloading", &JobSet::default(), 0));
}

#[test]
fn the_providers_words_carry_no_angle_bracket() {
    let line = provider_words("<script>alert(1)</script> <b>bold</b>");
    let inside = line.trim_start_matches("<untrusted-provider-text>").trim_end_matches("</untrusted-provider-text>");
    assert!(!inside.contains('<') && !inside.contains('>'), "{line}");
    assert!(inside.contains("\u{2039}script\u{203a}"), "{line}");
}

#[tokio::test]
async fn a_conversation_whose_origin_cannot_be_read_gets_no_paid_job() {
    let r = jrig().await;
    let out = r.media.start_job(r.video("no-such-conversation"), "create_video").await.unwrap_err();
    assert!(out.content.contains("this conversation's record could not be read, so no paid job is started; the daemon log has the reason"), "{}", out.content);
    assert!(r.fake.calls().is_empty());
}
