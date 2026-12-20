//! What a run will cost before it starts (training.md section 15): requests, dollars, hours, disk. Rough, and said to be: the page shows it as an
//! estimate; the budget is what is enforced.

use serde_json::{json, Value};

use super::students::Student;
use super::teacher::TeacherInfo;
use super::types::RunConfig;

const PROMPT_TOKENS: u64 = 900;
const ANSWER_TOKENS: u64 = 1500;

pub fn estimate(config: &RunConfig, teacher: &TeacherInfo, student: &Student) -> Value {
    let b = &config.budget;
    let requests = (b.samples as f64 * 1.2).ceil();
    let cost = teacher.pricing.cost_of(PROMPT_TOKENS, ANSWER_TOKENS).map(|c| c * requests);
    let seconds_per_request = if teacher.local { 40.0 } else { 25.0 };
    let generate = (requests * seconds_per_request / b.concurrency as f64).max(requests / b.requests_per_minute as f64 * 60.0) / 60.0;
    let validate = b.samples as f64 * 6.0 / super::validate::SLOTS as f64 / 60.0;
    let train_samples = b.samples as f64 * 0.6 * 0.85;
    let epochs = if config.try_pipeline { 1.0 } else { 2.0 };
    let per_sample = student.need_mb as f64 / 2200.0;
    let train = if config.try_pipeline { 8.0 } else { train_samples * epochs * per_sample / 60.0 + 5.0 };
    let evaluate = b.samples as f64 * 0.6 * 0.15 * 2.0 * 20.0 / 60.0 + 4.0;
    let disk = student.download_gb + student.gguf_gb + 1.2;
    let mut notes = vec!["The numbers are rough: the budget is what holds.".to_string()];
    if cost.is_none() {
        notes.push("This teacher has no listed price: the cost cannot be estimated; set a cap on requests.".into());
    }
    json!({
        "requests": requests as u64,
        "costUsd": cost,
        "minutes": {"generate": generate.ceil(), "validate": validate.ceil(), "train": train.ceil(), "evaluate": evaluate.ceil(), "total": (generate + validate + train + evaluate).ceil()},
        "diskGb": (disk * 10.0).round() / 10.0,
        "notes": notes,
    })
}

#[cfg(test)]
mod tests {
    use super::super::budget::Pricing;
    use super::super::types::tests::test_config;
    use super::*;

    fn teacher(local: bool, price: Option<(f64, f64)>) -> TeacherInfo {
        TeacherInfo { model_ref: "p::m".into(), name: "m".into(), tools: true, local, on_this_machine: local, pricing: Pricing { local, per_million: price } }
    }

    #[test]
    fn the_estimate_has_the_four_things_the_summary_shows() {
        let s = super::super::students::find("qwen2.5-coder-7b").unwrap();
        let mut c = test_config();
        c.budget.samples = 1000;
        let e = estimate(&c, &teacher(false, Some((3.0, 15.0))), &s);
        assert_eq!(e["requests"], 1200);
        let cost = e["costUsd"].as_f64().unwrap();
        assert!((cost - 1200.0 * (900.0 * 3.0 + 1500.0 * 15.0) / 1e6).abs() < 1e-9);
        assert!(e["minutes"]["total"].as_f64().unwrap() > e["minutes"]["train"].as_f64().unwrap());
        assert!(e["diskGb"].as_f64().unwrap() > 10.0);
        assert_eq!(estimate(&c, &teacher(true, None), &s)["costUsd"], 0.0);
        let unpriced = estimate(&c, &teacher(false, None), &s);
        assert!(unpriced["costUsd"].is_null() && unpriced["notes"].as_array().unwrap().len() == 2);
    }

    #[test]
    fn the_rate_limits_the_time_of_generation() {
        let s = super::super::students::find("qwen2.5-coder-7b").unwrap();
        let mut c = test_config();
        c.budget.samples = 600;
        c.budget.concurrency = 8;
        c.budget.requests_per_minute = 6;
        let slow = estimate(&c, &teacher(false, Some((1.0, 1.0))), &s)["minutes"]["generate"].as_f64().unwrap();
        c.budget.requests_per_minute = 600;
        let fast = estimate(&c, &teacher(false, Some((1.0, 1.0))), &s)["minutes"]["generate"].as_f64().unwrap();
        assert!(slow > 3.0 * fast, "{slow} {fast}");
    }
}
