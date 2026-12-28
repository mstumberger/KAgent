//! The scorecard's routes (workflows.md section 18.5): the filters, the bad ones, and Reset that needs its confirm. The numbers are tested in
//! `kagent-core/src/workflow/scorecard/tests.rs`.

use std::collections::HashMap;

use axum::http::StatusCode;
use kagent_core::workflow::scorecard::Row;
use kagent_core::workflow::class::TaskClass;
use serde_json::json;

use super::scorecard::{get, reset};
use super::tests::rig;

fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn row(i: u32, workflow: &str, class: TaskClass, age_days: i64) -> Row {
    Row { run: format!("run_{i}"), task: "T1".into(), role: "implementer".into(), workflow: workflow.into(), worker: "subagent:implementer".into(), model: "p::m".into(), class: Some(class), at: chrono::Utc::now().timestamp() - age_days * 86_400, outcome: "done".into(), rounds: 1, attempts: 1, ..Row::default() }
}

#[tokio::test]
async fn the_scorecard_is_read_with_its_filters_and_a_bad_one_is_refused() {
    let (runs, _dir) = rig().await;
    let empty = get(&runs.engine, &q(&[])).unwrap();
    assert_eq!((empty["rows"].clone(), empty["groups"].clone(), empty["minSamples"].clone(), empty["since"].clone()), (json!(0), json!([]), json!(5), json!(null)));
    // Six rows beside the runs, as the engine would have written them (the store reads the file on first use, so a new daemon).
    let (runs, dir) = rig().await;
    let e = &runs.engine;
    let rows: Vec<Row> = (0..6).map(|i| row(i, if i == 5 { "other" } else { "plan-implement-review" }, if i % 2 == 0 { TaskClass::Routine } else { TaskClass::Hard }, if i == 4 { 40 } else { 1 })).collect();
    std::fs::write(dir.path().join("scorecard.jsonl"), rows.iter().map(|r| serde_json::to_string(r).unwrap() + "\n").collect::<String>()).unwrap();
    let all = get(e, &q(&[])).unwrap();
    assert_eq!((all["rows"].clone(), all["groups"][0]["tasks"].clone(), all["groups"][0]["tooFew"].clone(), all["workflows"].clone()), (json!(6), json!(6), json!(false), json!(["other", "plan-implement-review"])));
    assert!(all["since"].as_i64().unwrap() > 0 && all["groups"][0]["class"].is_null(), "{all}");
    let one = get(e, &q(&[("workflow", "other")])).unwrap();
    assert_eq!((one["groups"][0]["tasks"].clone(), one["groups"][0]["tooFew"].clone()), (json!(1), json!(true)));
    assert_eq!(get(e, &q(&[("days", "7")])).unwrap()["groups"][0]["tasks"], json!(5), "the row 40 days old is outside the window");
    let split = get(e, &q(&[("byClass", "1")])).unwrap();
    assert_eq!(split["groups"].as_array().unwrap().len(), 2, "{split}");
    let classes: Vec<&str> = split["groups"].as_array().unwrap().iter().map(|g| g["class"].as_str().unwrap()).collect();
    assert!(classes.contains(&"routine") && classes.contains(&"hard"), "{classes:?}");
    for bad in ["0", "-3", "abc", "3651", "1.5"] {
        assert_eq!(get(e, &q(&[("days", bad)])).unwrap_err().0, StatusCode::BAD_REQUEST, "days={bad}");
    }
}

#[tokio::test]
async fn reset_needs_the_owners_confirm_and_nothing_else() {
    let (runs, dir) = rig().await;
    let e = &runs.engine;
    let file = dir.path().join("scorecard.jsonl");
    std::fs::write(&file, serde_json::to_string(&row(1, "w", TaskClass::Routine, 1)).unwrap() + "\n").unwrap();
    assert_eq!(get(e, &q(&[])).unwrap()["rows"], json!(1));
    for body in [json!({}), json!({"confirm": false}), json!({"confirm": "yes"}), json!({"confirm": true, "workflow": "w"}), json!("x"), json!(null)] {
        assert_eq!(reset(e, &body).unwrap_err().0, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(file.exists() && get(e, &q(&[])).unwrap()["rows"] == json!(1), "a refused reset removes nothing");
    assert_eq!(reset(e, &json!({"confirm": true})).unwrap(), json!({"ok": true, "removed": 1}));
    assert!(!file.exists());
    assert_eq!(get(e, &q(&[])).unwrap()["rows"], json!(0));
}

#[tokio::test]
async fn replays_of_backtests_are_left_out_of_the_rows_the_date_and_the_workflows() {
    let (runs, dir) = rig().await;
    let e = &runs.engine;
    let real = row(1, "real", TaskClass::Routine, 1);
    let replay = Row { backtest: true, ..row(2, "only-replayed", TaskClass::Routine, 9) };
    std::fs::write(dir.path().join("scorecard.jsonl"), [&real, &replay].map(|r| serde_json::to_string(r).unwrap() + "\n").concat()).unwrap();
    let plain = get(e, &q(&[])).unwrap();
    assert_eq!((plain["rows"].clone(), plain["since"].clone(), plain["workflows"].clone()), (json!(1), json!(real.at), json!(["real"])), "{plain}");
    let asked = get(e, &q(&[("backtests", "1")])).unwrap();
    assert_eq!((asked["rows"].clone(), asked["since"].clone(), asked["workflows"].clone()), (json!(2), json!(replay.at), json!(["only-replayed", "real"])), "{asked}");
}
