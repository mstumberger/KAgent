//! agent-loop.md G.4, the third recording: a burst of web searches replayed through the loop with the real `web_search` tool over the
//! loopback fake. The first three run, the fourth within ten seconds is refused (web.md section 3.1).

use kagent_core::protocol::ToolCallStatus;
use kagent_core::recording::Recording;
use kagent_core::replay::{replay, ReplayOptions};

use super::*;

const BURST: &str = include_str!("../../../../../kagent-core/tests/sessions/search-burst.json");

#[tokio::test]
async fn a_burst_of_four_searches_runs_three_and_refuses_the_fourth() {
    let fake = fake().await;
    let web = Arc::new(build(&fake, json!({}), None, BOTH));
    let rec = Recording::parse(BURST).unwrap();
    let report = replay(&rec, ReplayOptions { real: vec![web.search_tool()], today: None }).await;
    let by = |status: ToolCallStatus| report.calls.iter().filter(|c| c.status == status).count();
    assert_eq!((report.calls.len(), by(ToolCallStatus::Ok), by(ToolCallStatus::NotDone)), (4, 3, 1), "{}", report.render());
    let refused = report.calls.iter().find(|c| c.status == ToolCallStatus::NotDone).unwrap();
    assert!(refused.output.starts_with("not done: a fourth search within 10 seconds was not run. Next: read the results you already have first"), "{}", refused.output);
    assert!(report.calls.iter().filter(|c| c.status == ToolCallStatus::Ok).all(|c| c.output.contains("Results of")), "the real tool answered: {}", report.render());
    assert!(report.asked.is_empty() && !report.exhausted, "a search asks nobody: {}", report.render());
    assert!(report.answer.contains("The fourth was refused"));
}
