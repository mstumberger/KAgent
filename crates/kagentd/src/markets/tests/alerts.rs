use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::json;

use super::*;
use crate::markets::env::Env;
use crate::markets::guard::forbidden;
use crate::markets::port::MarketsPort;
use crate::markets::store::tests::event;
use crate::markets::types::{Event, Source, Urgency};

#[derive(Default)]
pub struct FakeEnv {
    pub sent: Mutex<Vec<(String, String)>>,
    pub chat: bool,
    pub voice: bool,
}

#[async_trait]
impl Env for FakeEnv {
    async fn telegram_event(&self, id: &str, text: &str) -> bool {
        self.sent.lock().unwrap().push((format!("telegram-card:{id}"), text.into()));
        self.chat
    }
    async fn telegram_text(&self, text: &str) -> bool {
        self.sent.lock().unwrap().push(("telegram".into(), text.into()));
        self.chat
    }
    async fn desktop(&self, title: &str, body: &str) {
        self.sent.lock().unwrap().push((format!("desktop:{title}"), body.into()));
    }
    async fn say(&self, text: &str) -> bool {
        self.sent.lock().unwrap().push(("spoken".into(), text.into()));
        self.voice
    }
    fn brain_cloud(&self) -> Option<String> {
        None
    }
}

impl FakeEnv {
    pub fn kinds(&self) -> Vec<String> {
        self.sent.lock().unwrap().iter().map(|(k, _)| k.clone()).collect()
    }
}

pub fn now_event(id: &str, topic: &str, ts: i64) -> Event {
    let mut e = event(id, ts);
    e.title = format!("{topic} exchange halts withdrawals {id}");
    e.sources = vec![Source { feed: "a".into(), feed_name: "A".into(), link: format!("https://a.example/{id}"), title: e.title.clone(), ts }, Source { feed: "b".into(), feed_name: "B".into(), link: format!("https://b.example/{id}"), title: e.title.clone(), ts }];
    e.assets = vec![topic.into()];
    e.urgency = Urgency::Now;
    e.rule = "severe".into();
    e.why = "rule \"severe\": a severe type (2 sources)".into();
    e
}

async fn on(chat: bool) -> (Rig, Arc<FakeEnv>) {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    let env = Arc::new(FakeEnv { chat, ..Default::default() });
    r.markets.set_env(env.clone());
    (r, env)
}

fn put(r: &Rig, e: &Event) {
    r.markets.store.save_event(e).unwrap();
}

#[tokio::test]
async fn now_alerts_go_to_telegram_and_the_desktop_with_their_evidence_and_not_advice() {
    let (r, env) = on(true).await;
    put(&r, &now_event("e1", "BTC", T0 - 60));
    r.markets.announce().await;
    assert_eq!(env.kinds(), ["telegram-card:e1", "desktop:Market alert"]);
    let text = env.sent.lock().unwrap()[0].1.clone();
    assert!(text.contains("https://a.example/e1") && text.contains("https://b.example/e1") && text.ends_with("Not advice."), "{text}");
    assert!(forbidden(&text).is_empty());
    let e = r.markets.store.event("e1").unwrap();
    assert_eq!((e.alerted, e.told.clone()), (Some(T0), vec!["telegram".to_string(), "desktop".to_string()]));
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 2, "an alert is told once");
}

#[tokio::test]
async fn the_channels_of_an_urgency_and_the_spoken_switch_are_respected() {
    let (r, env) = on(true).await;
    r.set(json!({"markets": {"channels": {"now": {"telegram": false, "desktop": true}}}}));
    put(&r, &now_event("e1", "BTC", T0 - 60));
    r.markets.announce().await;
    assert_eq!(env.kinds(), ["desktop:Market alert"], "spoken is off by default and Telegram is switched off");
    let (r, env) = on(true).await;
    r.set(json!({"markets": {"spokenAlerts": true}}));
    put(&r, &now_event("e1", "BTC", T0 - 60));
    r.markets.announce().await;
    assert!(env.kinds().contains(&"spoken".to_string()));
    let spoken = env.sent.lock().unwrap().iter().find(|(k, _)| k == "spoken").unwrap().1.clone();
    assert!(spoken.ends_with("Not advice."), "{spoken}");
}

#[tokio::test]
async fn at_most_three_an_hour_and_the_rest_fold_into_one_message() {
    let (r, env) = on(true).await;
    r.set(json!({"markets": {"channels": {"now": {"telegram": true, "desktop": false}}}}));
    for n in 0..6 {
        put(&r, &now_event(&format!("e{n}"), &format!("C{n}"), T0 - 60 + n));
    }
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 3, "three go out, three fold: {:?}", env.kinds());
    r.advance(1800);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 3, "the hour is not over");
    r.advance(1900);
    r.markets.announce().await;
    let kinds = env.kinds();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    let folded = env.sent.lock().unwrap()[3].1.clone();
    assert!(folded.starts_with("3 more market alerts") && folded.ends_with("Not advice."), "{folded}");
    r.advance(10);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 4, "folded once");
}

#[tokio::test]
async fn quiet_hours_hold_every_alert_for_the_morning_summary() {
    let (r, env) = on(true).await;
    // 23:30 UTC with the default quiet hours 23:00-07:00 (the test clock is UTC).
    r.clock.0.store(T0 + 11 * 3600 + 30 * 60, std::sync::atomic::Ordering::SeqCst);
    let now = r.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    put(&r, &now_event("night", "BTC", now - 60));
    r.markets.announce().await;
    assert!(env.kinds().is_empty(), "nothing wakes the owner");
    assert!(r.markets.store.event("night").unwrap().held);
    // 07:00 and later: the alert is not sent late; it is in the summary, which comes 90 minutes after the quiet hours.
    r.advance(7 * 3600 + 31 * 60);
    r.markets.announce().await;
    assert!(env.kinds().is_empty(), "07:01: the quiet hours are over, the morning summary is not due yet");
    r.advance(90 * 60);
    r.markets.announce().await;
    assert_eq!(env.kinds(), ["telegram"], "{:?}", env.kinds());
    let text = env.sent.lock().unwrap()[0].1.clone();
    assert!(text.starts_with("Markets, since yesterday:") && text.contains("BTC exchange halts") && text.contains("held during the quiet hours") && text.ends_with("Not advice."), "{text}");
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 1, "once a day");
    assert!(r.markets.morning_block().is_none(), "the morning report finds nothing left to add");
}

#[tokio::test]
async fn the_morning_block_of_the_report_marks_what_it_told() {
    let (r, env) = on(true).await;
    let mut e = event("d1", T0 - 3600);
    e.title = "Nvidia unveils a chip".into();
    e.urgency = Urgency::Soon;
    e.sources = vec![Source { feed: "a".into(), feed_name: "A".into(), link: String::new(), title: e.title.clone(), ts: T0 - 3600 }];
    put(&r, &e);
    let block = r.markets.morning_block().unwrap();
    assert!(block.contains("Nvidia unveils a chip") && block.ends_with("Not advice."));
    assert!(r.markets.morning_block().is_none());
    r.markets.announce().await;
    assert!(env.kinds().iter().all(|k| k != "telegram" || false) || env.sent.lock().unwrap().iter().all(|(_, t)| !t.contains("since yesterday")), "no second morning summary");
    r.set(json!({"markets": {"enabled": false}}));
    assert!(r.markets.morning_block().is_none(), "off: no block");
}

#[tokio::test]
async fn soon_events_come_in_a_digest_every_two_hours_in_the_day_and_the_evening_summary_once() {
    let (r, env) = on(true).await;
    r.markets.announce().await; // starts the two-hour clock (12:00)
    let mut e = event("s1", T0 - 600);
    e.title = "Fed holds rates steady".into();
    e.urgency = Urgency::Soon;
    e.sources = vec![Source { feed: "a".into(), feed_name: "A".into(), link: "https://a.example/s1".into(), title: e.title.clone(), ts: T0 - 600 }];
    put(&r, &e);
    r.advance(3600);
    r.markets.announce().await;
    assert!(env.kinds().is_empty(), "13:00: not two hours yet");
    r.advance(3700);
    r.markets.announce().await;
    assert_eq!(env.kinds(), ["telegram"], "14:01");
    assert!(env.sent.lock().unwrap()[0].1.starts_with("Market update:"));
    r.advance(2 * 3600 + 10);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 1, "16:03: nothing new, nothing sent");
    // 18:00: the evening summary, once.
    r.advance(2 * 3600);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 2);
    assert!(env.sent.lock().unwrap()[1].1.starts_with("Markets today:"));
    r.advance(600);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 2);
}

#[tokio::test]
async fn off_tells_nobody_and_a_mute_lowers_the_next_alert_of_its_topic() {
    let (r, env) = on(true).await;
    r.set(json!({"markets": {"enabled": false}}));
    put(&r, &now_event("e1", "BTC", T0 - 60));
    r.markets.announce().await;
    assert!(env.kinds().is_empty());
    r.set(json!({"markets": {"enabled": true}}));
    let said = r.markets.mute("e1", 4).unwrap();
    assert!(said.contains("Muted for 4 hours: BTC") && said.ends_with("Not advice."), "{said}");
    r.markets.announce().await;
    assert!(env.kinds().is_empty(), "muted");
    assert_eq!(r.markets.store.event("e1").unwrap().urgency, Urgency::Digest);
    put(&r, &now_event("e2", "ETH", T0 - 30));
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 2, "another topic is not muted");
    r.advance(4 * 3600 + 5);
    put(&r, &now_event("e3", "BTC", T0 + 4 * 3600));
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 4, "four hours later the mute is over");
    assert!(r.markets.mute("nope", 4).is_none() && r.markets.details("nope").is_none());
    assert!(r.markets.details("e3").unwrap().contains("Sources (2)"));
}
