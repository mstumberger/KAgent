use std::sync::Arc;

use chrono::{Local, TimeZone};
use kagent_core::model::CallSource;
use kagent_core::protocol::{AgentEvent, Usage};
use kagent_providers::usage::UsageSink;
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use super::store::{Counters, Window};
use super::UsageHub;

pub(super) fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<Local> {
    Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().expect("a local time that exists")
}

pub(super) fn usage(i: u64, o: u64) -> Usage {
    Usage { input_tokens: i, output_tokens: o, ..Default::default() }
}

#[test]
fn an_answer_is_added_to_the_minute_the_day_and_the_month() {
    let c = Counters::memory().unwrap();
    let t = at(2026, 11, 28, 9, 30);
    c.record(t, "gemini", "flash", "chat", 100, 20, None).unwrap();
    c.record(t, "gemini", "flash", "chat", 50, 5, None).unwrap();
    c.record(t, "gemini", "pro", "chat", 10, 1, None).unwrap();
    c.record(t, "nvidia", "x", "chat", 999, 999, None).unwrap();
    for w in [Window::Minute, Window::Day, Window::Month] {
        let totals = c.totals("gemini", w, t);
        assert_eq!((totals.requests, totals.input_tokens, totals.output_tokens), (3, 160, 26), "{w:?}");
    }
    let per = c.per_model("gemini", t);
    assert_eq!(per.iter().map(|m| (m.model.as_str(), m.today.requests, m.month.input_tokens)).collect::<Vec<_>>(), [("flash", 2, 150), ("pro", 1, 10)], "the busiest first");
}

#[test]
fn who_used_it_is_kept_apart() {
    let c = Counters::memory().unwrap();
    let t = at(2026, 11, 28, 9, 30);
    for source in ["chat", "chat", "task", "subagent", "voice", "other"] {
        c.record(t, "gemini", "flash", source, 1, 1, None).unwrap();
    }
    assert_eq!(c.by_source("gemini", t), [("chat".to_string(), 2), ("other".to_string(), 1), ("subagent".to_string(), 1), ("task".to_string(), 1), ("voice".to_string(), 1)]);
    assert_eq!(c.totals("gemini", Window::Day, t).requests, 6, "the total is all of them");
}

#[test]
fn the_next_minute_day_and_month_start_new_rows() {
    let c = Counters::memory().unwrap();
    c.record(at(2026, 11, 30, 23, 59), "gemini", "flash", "chat", 10, 1, None).unwrap();
    // The next minute, the same day.
    assert_eq!(c.totals("gemini", Window::Minute, at(2026, 11, 30, 23, 59)).requests, 1);
    // Across midnight: a new day and a new month (November ends on the 30th).
    let next = at(2026, 12, 1, 0, 0);
    assert_eq!(c.totals("gemini", Window::Minute, next).requests, 0);
    assert_eq!(c.totals("gemini", Window::Day, next).requests, 0, "today is empty after midnight");
    assert_eq!(c.totals("gemini", Window::Month, next).requests, 0, "and the month is a new one");
    c.record(next, "gemini", "flash", "chat", 5, 1, None).unwrap();
    assert_eq!(c.totals("gemini", Window::Day, next).input_tokens, 5);
    assert_eq!(c.totals("gemini", Window::Day, at(2026, 11, 30, 12, 0)).input_tokens, 10, "yesterday is kept");
    assert_eq!(c.totals("gemini", Window::Month, at(2026, 11, 2, 12, 0)).requests, 1);
    // A year ends: December to January.
    c.record(at(2026, 12, 31, 23, 59), "gemini", "flash", "chat", 1, 1, None).unwrap();
    assert_eq!(c.totals("gemini", Window::Month, at(2027, 1, 1, 0, 0)).requests, 0);
}

#[test]
fn rows_older_than_13_months_are_pruned() {
    let c = Counters::memory().unwrap();
    c.record(at(2025, 9, 15, 10, 0), "gemini", "flash", "chat", 1, 1, None).unwrap();
    c.record(at(2025, 10, 15, 10, 0), "gemini", "flash", "chat", 1, 1, None).unwrap();
    c.record(at(2026, 11, 28, 10, 0), "gemini", "flash", "chat", 1, 1, None).unwrap();
    // 13 months before 2026-11-28 is 2025-10-28: September's rows go, October 15th's day and minute go, its month (2025-10) stays.
    let gone = c.prune(at(2026, 11, 28, 12, 0));
    assert!(gone >= 3, "{gone}");
    assert_eq!(c.totals("gemini", Window::Month, at(2025, 9, 15, 0, 0)).requests, 0);
    assert_eq!(c.totals("gemini", Window::Day, at(2025, 10, 15, 0, 0)).requests, 0);
    assert_eq!(c.totals("gemini", Window::Month, at(2025, 10, 15, 0, 0)).requests, 1, "the month of the cutoff is kept");
    assert_eq!(c.totals("gemini", Window::Day, at(2026, 11, 28, 0, 0)).requests, 1);
    assert_eq!(c.rows(Window::Minute), 1);
}

pub(super) fn hub() -> (tempfile::TempDir, Arc<UsageHub>, broadcast::Receiver<AgentEvent>) {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.add_from_template("gemini", None, None, Some("sk-SECRET-KEY-1234".into()), Default::default(), None).unwrap();
    providers.add_from_template("ollama", None, Some("http://127.0.0.1:11434/v1".into()), None, Default::default(), None).unwrap();
    let (tx, rx) = broadcast::channel(16);
    (dir, UsageHub::new(Counters::memory().unwrap(), providers, Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults())), tx), rx)
}

#[test]
fn the_view_lists_every_provider_with_its_counters() {
    let (_d, hub, _rx) = hub();
    let t = at(2026, 11, 28, 9, 30);
    hub.count_at(t, "gemini", "gemini-3.8-flash", CallSource::Chat, &usage(100, 10));
    let v = hub.view_at(t);
    let rows = v["providers"].as_array().unwrap();
    assert_eq!(rows.iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["gemini", "ollama"], "every provider, in the providers' order");
    let g = &rows[0];
    assert_eq!((g["today"]["requests"].as_u64(), g["today"]["inputTokens"].as_u64(), g["month"]["outputTokens"].as_u64()), (Some(1), Some(100), Some(10)));
    assert_eq!(g["models"][0]["model"], "gemini-3.8-flash");
    assert_eq!((g["local"].as_bool(), rows[1]["local"].as_bool()), (Some(false), Some(true)));
    assert_eq!(rows[1]["today"]["requests"], 0, "a provider that was not used has zeros");
}

#[test]
fn no_key_and_no_token_is_in_the_view() {
    let (_d, hub, _rx) = hub();
    hub.count_at(at(2026, 11, 28, 9, 30), "gemini", "m", CallSource::Chat, &usage(1, 1));
    let text = hub.view().to_string();
    for secret in ["SECRET", "sk-", "apiKey", "apiKeyMasked", "Bearer", "token\""] {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
}

#[tokio::test]
async fn the_event_comes_at_most_every_30_seconds() {
    let (_d, hub, mut rx) = hub();
    let t = at(2026, 11, 28, 9, 30);
    let seen = |rx: &mut broadcast::Receiver<AgentEvent>| {
        let mut n = 0;
        while let Ok(ev) = rx.try_recv() {
            assert!(matches!(ev, AgentEvent::UsageChanged { ref provider } if provider == "gemini"));
            n += 1;
        }
        n
    };
    hub.count_at(t, "gemini", "m", CallSource::Chat, &usage(1, 1));
    assert_eq!(seen(&mut rx), 1, "the first answer");
    hub.count_at(t + chrono::Duration::seconds(10), "gemini", "m", CallSource::Chat, &usage(1, 1));
    hub.count_at(t + chrono::Duration::seconds(29), "gemini", "m", CallSource::Chat, &usage(1, 1));
    assert_eq!(seen(&mut rx), 0, "nothing inside 30 s");
    hub.count_at(t + chrono::Duration::seconds(31), "gemini", "m", CallSource::Chat, &usage(1, 1));
    assert_eq!(seen(&mut rx), 1, "and again after 30 s");
    hub.count_at(t + chrono::Duration::seconds(32), "ollama", "m", CallSource::Chat, &usage(1, 1));
    assert!(matches!(rx.try_recv(), Ok(AgentEvent::UsageChanged { provider }) if provider == "ollama"), "each provider has its own clock");
}

#[test]
fn the_sink_counts_under_the_source_of_the_turn() {
    let (_d, hub, _rx) = hub();
    hub.counted("gemini", "m", CallSource::Task, &usage(7, 3));
    let now = Local::now();
    assert_eq!(hub.counters.by_source("gemini", now), [("task".to_string(), 1)]);
}

#[test]
fn the_cost_an_answer_reports_is_counted_per_model_and_none_is_never_invented() {
    let c = Counters::memory().unwrap();
    let t = at(2026, 11, 28, 9, 30);
    c.record(t, "opencode", "gpt-5", "chat", 100, 20, Some(0.0125)).unwrap();
    c.record(t, "opencode", "gpt-5", "chat", 50, 5, Some(0.0075)).unwrap();
    c.record(t, "opencode", "gpt-5", "chat", 50, 5, None).unwrap();
    c.record(t, "opencode", "free-one", "chat", 10, 1, Some(0.0)).unwrap();
    c.record(t, "gemini", "flash", "chat", 10, 1, None).unwrap();
    c.record(at(2026, 11, 2, 9, 30), "opencode", "gpt-5", "chat", 1, 1, Some(1.0)).unwrap();
    let today = c.totals("opencode", Window::Day, t);
    assert_eq!((today.requests, today.cost_usd), (4, Some(0.02)), "three reported, one did not: the sum of what was reported");
    assert!((c.totals("opencode", Window::Month, t).cost_usd.unwrap() - 1.02).abs() < 1e-9, "this month, the other day included");
    assert_eq!(c.totals("gemini", Window::Day, t).cost_usd, None, "a provider that reports no cost has none: not 0");
    assert_eq!(c.totals("gemini", Window::Month, at(2026, 10, 5, 9, 0)).cost_usd, None, "an empty window has none either");
    let models = c.per_model("opencode", t);
    let by = |m: &str| models.iter().find(|x| x.model == m).unwrap().clone();
    assert!((by("gpt-5").today.cost_usd.unwrap() - 0.02).abs() < 1e-9 && (by("gpt-5").month.cost_usd.unwrap() - 1.02).abs() < 1e-9);
    assert_eq!(by("free-one").today.cost_usd, Some(0.0), "a free model that said 0 spent $0.00");
    assert_eq!(serde_json::to_value(today).unwrap()["costUsd"], 0.02);
    assert!(serde_json::to_value(c.totals("gemini", Window::Day, t)).unwrap()["costUsd"].is_null());
    // A negative or non-finite cost is no cost.
    c.record(t, "x", "m", "chat", 1, 1, Some(-3.0)).unwrap();
    c.record(t, "x", "m", "chat", 1, 1, Some(f64::NAN)).unwrap();
    assert_eq!(c.totals("x", Window::Day, t).cost_usd, None);
}

#[test]
fn a_counters_file_of_before_gets_the_cost_columns_and_keeps_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE usage(win TEXT NOT NULL, start TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, source TEXT NOT NULL,
               requests INTEGER NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, PRIMARY KEY(win, start, provider, model, source)) WITHOUT ROWID;
             INSERT INTO usage VALUES('day','2026-11-28','gemini','flash','chat',7,70,7);",
        )
        .unwrap();
    }
    let c = Counters::open(&path).unwrap();
    let t = at(2026, 11, 28, 9, 30);
    let old = c.totals("gemini", Window::Day, t);
    assert_eq!((old.requests, old.input_tokens, old.cost_usd), (7, 70, None), "old rows have no cost");
    c.record(t, "gemini", "flash", "chat", 1, 1, Some(0.5)).unwrap();
    assert_eq!(c.totals("gemini", Window::Day, t).cost_usd, Some(0.5));
    assert_eq!(Counters::open(&path).unwrap().totals("gemini", Window::Day, t).requests, 8, "opened again: nothing is added twice");
}

#[test]
fn an_answer_that_reports_its_cost_and_billing_shows_on_the_view() {
    use kagent_core::protocol::Allowance;
    let (_d, hub, _rx) = hub();
    let t = at(2026, 11, 28, 9, 30);
    let said = Usage { input_tokens: 10, output_tokens: 2, cost: Some(0.25), billing_source: Some("allowance".into()), allowance: Some(Allowance { total: 10.0, left: 7.5 }), ..Default::default() };
    hub.count_at(t, "gemini", "flash", CallSource::Chat, &said);
    hub.count_at(t, "gemini", "flash", CallSource::Chat, &usage(5, 1));
    let v = hub.view_at(t);
    let row = |id: &str| v["providers"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
    let g = row("gemini");
    assert_eq!((g["today"]["requests"].as_u64(), g["today"]["costUsd"].as_f64(), g["month"]["costUsd"].as_f64()), (Some(2), Some(0.25), Some(0.25)), "the answer that said nothing adds nothing");
    assert_eq!(g["models"][0]["today"]["costUsd"], 0.25);
    assert_eq!(g["billedFrom"], "allowance");
    let allowance = g["limits"].as_array().unwrap().iter().find(|l| l["id"] == "allowance").expect("the allowance is a limit");
    assert_eq!((allowance["unit"].as_str(), allowance["used"].as_u64(), allowance["total"].as_u64(), allowance["source"].as_str()), (Some("usd"), Some(250), Some(1000), Some("provider")));
    let o = row("ollama");
    assert!(o["today"]["costUsd"].is_null() && o["billedFrom"].is_null() && o["limits"].as_array().unwrap().is_empty(), "a provider that reports nothing shows nothing");
}

#[test]
fn a_named_credential_is_counted_and_limited_apart_and_listed_after_its_provider() {
    let (_d, hub, _rx) = hub();
    hub.providers.add_credential("gemini", "work", "work-key-ZZZZ-9999").unwrap();
    let t = at(2026, 11, 28, 9, 30);
    hub.count_at(t, "gemini", "m", CallSource::Chat, &usage(10, 1));
    hub.count_at(t, "gemini#work", "m", CallSource::Chat, &usage(500, 50));
    hub.count_at(t, "gemini#work", "m", CallSource::Task, &usage(500, 50));
    let v = hub.view_at(t);
    let rows = v["providers"].as_array().unwrap();
    assert_eq!(rows.iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["gemini", "gemini#work", "ollama"]);
    assert_eq!((rows[0]["today"]["requests"].as_u64(), rows[1]["today"]["requests"].as_u64(), rows[1]["account"].as_bool(), rows[1]["name"].as_str()), (Some(1), Some(2), Some(true), Some("Google Gemini (work)")));
    assert!(!v.to_string().contains("ZZZZ"), "a name, never a key");
    // A credential that was never used and has no limit has no row.
    hub.providers.add_credential("gemini", "idle", "idle-key").unwrap();
    assert_eq!(hub.view_at(t)["providers"].as_array().unwrap().len(), 3);
    // A known limit of the provider is counted against each account on its own.
    hub.settings.write().unwrap().patch(serde_json::json!({"usage": {"knownLimits": {"gemini": [{"window": "day", "unit": "requests", "total": 10}]}}})).unwrap();
    let v = hub.view_at(t);
    let used = |i: usize| v["providers"][i]["limits"][0]["used"].as_u64();
    assert_eq!((used(0), used(1)), (Some(1), Some(2)));
    assert_eq!(v["providers"].as_array().unwrap().len(), 4, "the idle credential has a row once it has a limit");
}

/// context.md section 6.4: the cache parts of a prompt are stored with it; a file of before gets the columns and keeps its rows.
#[test]
fn the_cache_parts_of_a_prompt_are_stored_and_a_file_of_before_gets_the_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE usage(win TEXT NOT NULL, start TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, source TEXT NOT NULL,
               requests INTEGER NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, cost_micro INTEGER NOT NULL DEFAULT 0,
               costed INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(win, start, provider, model, source)) WITHOUT ROWID;
             INSERT INTO usage VALUES('day','2026-12-12','anthropic','claude-x','chat',2,500,20,0,0);",
        )
        .unwrap();
    }
    let c = Counters::open(&path).unwrap();
    let old = c.days("2026-12-12", "2026-12-12");
    assert_eq!((old[0].input_tokens, old[0].cache), (500, super::store::Cache::default()), "an old row keeps its tokens and has no cache parts");
    c.record_cached(at(2026, 12, 12, 9, 30), "anthropic", "claude-x", "chat", (84_920, 40), super::store::Cache { read: 84_000, write: 800 }, &super::store::reported(None)).unwrap();
    let row = &Counters::open(&path).unwrap().days("2026-12-12", "2026-12-12")[0];
    assert_eq!((row.requests, row.input_tokens, row.cache.read, row.cache.write), (3, 85_420, 84_000, 800), "opened again: added once, the columns stay");
}

#[test]
fn a_counted_answer_stores_what_it_read_from_and_wrote_to_the_cache() {
    let (_d, hub, _rx) = hub();
    let t = at(2026, 12, 12, 9, 30);
    let said = Usage { input_tokens: 10_000, cache_read_tokens: 9_000, cache_write_tokens: 700, output_tokens: 5, ..Default::default() };
    hub.count_at(t, "gemini", "m", CallSource::Chat, &said);
    let row = &hub.counters.days("2026-12-12", "2026-12-12")[0];
    assert_eq!((row.input_tokens, row.cache.read, row.cache.write), (10_000, 9_000, 700));
}
