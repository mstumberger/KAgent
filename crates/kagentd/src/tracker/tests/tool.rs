//! `time`, the status and the totals: what a model, a route or the tray may be told (P11 and P13).

use std::sync::OnceLock;

use kagent_core::tool::{Tool, ToolContext};
use serde_json::{json, Value};

use super::attend::{rig, TRig};
use super::super::tool::{describe_for, TimeTool};
use super::super::withhold::Withhold;
use super::*;

const SECRET: &str = "Salary negotiation - Brave";

/// A tracker that recorded 30 minutes on the branch KA-31 in the project `kagent`, and 10 minutes elsewhere with a title that must stay home.
async fn recorded() -> TRig {
    let mut r = rig(json!({}));
    r.work(30, at("jetbrains-idea", "kagent \u{2013} main.rs")).await;
    r.work(10, at("brave-browser", SECRET)).await;
    r
}

fn tool(r: &TRig) -> TimeTool {
    let cell: Arc<OnceLock<Arc<Tracker>>> = Default::default();
    let _ = cell.set(r.t.clone());
    TimeTool::new(cell)
}

async fn run(t: &TimeTool, input: Value) -> kagent_core::tool::ToolOutput {
    t.call(input, ToolContext::standalone(std::time::Duration::from_secs(5), 24_000)).await.unwrap()
}

#[tokio::test]
async fn the_tool_gives_totals_per_project_and_ticket_for_a_day_and_a_week() {
    let r = recorded().await;
    let t = tool(&r);
    // The fake clock is in January 1970: the day of the samples.
    let day = run(&t, json!({"action": "day", "date": "1970-01-12"})).await;
    assert!(!day.is_error, "{}", day.content);
    assert!(day.content.contains("Tracked time on 1970-01-12"), "{}", day.content);
    assert!(day.content.contains("Work 30 min") && day.content.contains("outside work 9 min"), "{}", day.content);
    assert!(day.content.contains("By project: kagent 30 min") && day.content.contains("By ticket: KA-31 30 min"), "{}", day.content);
    let week = run(&t, json!({"action": "week", "date": "1970-01-14"})).await;
    assert!(week.content.contains("the week of 1970-01-12") && week.content.contains("1970-01-12: work 30 min, outside work 9 min."), "{}", week.content);
    assert!(week.content.contains("By ticket: KA-31 30 min"), "{}", week.content);
    let bad = run(&t, json!({"action": "day"})).await;
    assert!(bad.content.contains("YYYY-MM-DD"), "{}", bad.content);
    assert!(run(&t, json!({"action": "list"})).await.is_error, "there is no list of raw activities");
}

#[tokio::test]
async fn no_title_in_status_totals_or_the_tool() {
    let r = recorded().await;
    let t = tool(&r);
    let mut seen = Vec::new();
    for input in [json!({"action": "day", "date": "1970-01-12"}), json!({"action": "week", "date": "1970-01-12"}), json!({"action": "today"})] {
        seen.push(run(&t, input).await.content);
    }
    seen.push(r.t.view().await.to_string());
    seen.push(r.t.ticket_day("KA-31", Some("1970-01-12")).unwrap().to_string());
    for text in &seen {
        for word in [SECRET, "Salary", "main.rs", "brave"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }
    // The owner's own list on his own page does have them.
    assert!(r.t.day(Some("1970-01-12")).unwrap().to_string().contains("main.rs"));
}

#[tokio::test]
async fn the_time_tool_asks_before_a_cloud_brain_sees_totals() {
    let r = recorded().await;
    let t = tool(&r);
    let local = t.assess(&json!({"action": "today"}));
    assert!(local.read_only && !local.ask_first, "a local Brain: no card");
    *r.env.cloud.lock().unwrap() = Some("Google Gemini".into());
    let cloud = t.assess(&json!({"action": "week"}));
    assert!(cloud.ask_first && cloud.read_only, "a cloud Brain: the owner is asked first");
    assert!(cloud.summary.contains("Google Gemini") && cloud.summary.contains("cloud"), "the card says which provider: {}", cloud.summary);
}

#[tokio::test]
async fn off_there_is_nothing_to_read_and_the_tool_cannot_switch_it_on() {
    let r = rig(json!({"tracker": {"enabled": false}}));
    let t = tool(&r);
    let out = run(&t, json!({"action": "today"})).await;
    assert!(!out.is_error && out.content.contains("The time tracker is off"), "{}", out.content);
    assert!(describe_for(&r.t, "today", None, &Withhold::default()).unwrap().contains("Settings -> Time tracker"));
    assert!(t.contract().read_only);
    assert!(t.contract().input_schema.to_string().contains("today") && !t.contract().input_schema.to_string().contains("enable"), "no action starts anything");
}
