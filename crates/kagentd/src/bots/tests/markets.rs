//! `/markets`, `/events` and the buttons of a market alert (bots.md section 11), through the polling task with the fake Telegram.

use super::*;
use crate::bots::buttons::{Action, MarketPress};
use crate::markets::port::MarketsPort;

#[derive(Default)]
struct FakePort {
    muted: Mutex<Vec<(String, u32)>>,
}

impl MarketsPort for FakePort {
    fn watchlist_text(&self) -> String {
        "Watchlist:\n- BTC 59,655 (-2.5 %)\nBased on: the last quotes. Not advice.".into()
    }
    fn events_text(&self) -> String {
        "Market events, newest first:\n- “Fed holds” [soon, 2 sources]\nBased on: feeds. Not advice.".into()
    }
    fn details(&self, id: &str) -> Option<String> {
        (id == "ev1").then(|| "Details of ev1\nBased on: 2 sources. Not advice.".to_string())
    }
    fn mute(&self, id: &str, hours: u32) -> Option<String> {
        (id == "ev1").then(|| {
            self.muted.lock().unwrap().push((id.into(), hours));
            "Muted for 4 hours: BTC. Not advice.".to_string()
        })
    }
}

#[tokio::test]
async fn the_commands_are_registered_and_say_so_when_market_watch_is_not_running() {
    let r = rig().await.paired(json!({})).await;
    r.api.update(text(2, 42, "/markets"));
    assert!(r.api.until(|s| s.text == "Market watch is not running.").await, "{:?}", r.api.sent());
    assert!(crate::bots::telegram::COMMANDS.iter().any(|(n, _)| *n == "markets") && crate::bots::telegram::COMMANDS.iter().any(|(n, _)| *n == "events"));
    assert!(crate::bots::telegram::HELP.contains("/markets") && crate::bots::telegram::HELP.contains("/events"));
}

#[tokio::test]
async fn markets_and_events_answer_from_the_port() {
    let r = rig().await.paired(json!({})).await;
    r.bots.bot.set_markets(Arc::new(FakePort::default()));
    r.api.update(text(2, 42, "/markets"));
    assert!(r.api.until(|s| s.text.starts_with("Watchlist:") && s.text.ends_with("Not advice.")).await);
    r.api.update(text(3, 42, "/events"));
    assert!(r.api.until(|s| s.text.starts_with("Market events") && s.text.ends_with("Not advice.")).await);
}

#[tokio::test]
async fn the_buttons_of_an_alert_give_details_and_mute_for_four_hours() {
    let r = rig().await.paired(json!({})).await;
    let port = Arc::new(FakePort::default());
    r.bots.bot.set_markets(port.clone());
    let rows = vec![vec![("Details".to_string(), Action::Market(MarketPress::Details("ev1".into()))), ("Mute this for 4 h".to_string(), Action::Market(MarketPress::Mute("ev1".into())))]];
    r.bots.bot.card(42, "market:ev1", "Market alert: “Fed holds”", rows).await.unwrap();
    let id = r.api.last_id();
    r.api.update(press(5, 42, id, &last_data(&r.api, "Details").unwrap()));
    assert!(r.api.until(|s| s.text.starts_with("Details of ev1")).await, "{:?}", r.api.sent());
    // A button works once, with its sibling: a second press is refused as every button is.
    r.api.update(press(6, 42, id, &last_data(&r.api, "Mute this for 4 h").unwrap()));
    assert!(eventually(|| port.muted.lock().unwrap().is_empty()).await, "the press of a used card does nothing");
    r.bots.bot.card(42, "market:ev1", "Market alert: “Fed holds”", vec![vec![("Mute this for 4 h".to_string(), Action::Market(MarketPress::Mute("ev1".into())))]]).await.unwrap();
    let id = r.api.last_id();
    r.api.update(press(7, 42, id, &last_data(&r.api, "Mute this for 4 h").unwrap()));
    assert!(r.api.until(|s| s.text.starts_with("Muted for 4 hours")).await);
    assert_eq!(*port.muted.lock().unwrap(), vec![("ev1".to_string(), 4)]);
}
