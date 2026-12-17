//! Holdings totals in one currency with the ECB reference rates (markets.md section 14.11): off until switched on, the date of the rate shown, a missing or
//! old rate is "unknown", the file is untrusted data with a size limit. The fixtures are from documentation (plans/facts-ecb-rates.md), not recorded; no network.

use serde_json::{json, Value};

use super::owner_rules::{quote, seed};
use super::*;
use crate::markets::amount;
use crate::markets::fx::{convert_totals, parse_ecb, Rates, View, MAX_BYTES};
use crate::markets::holdings::LotInput;
use crate::web::fake::Reply;

/// From documentation, not recorded: the shape of the daily file, with the date of `T0` (2026-11-27).
const DAILY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gesmes:Envelope xmlns:gesmes=\"http://www.gesmes.org/xml/2002-08-01\" xmlns=\"http://www.ecb.int/vocabulary/2002-08-01/eurofxref\">\n  <gesmes:subject>Reference rates</gesmes:subject>\n  <gesmes:Sender><gesmes:name>European Central Bank</gesmes:name></gesmes:Sender>\n  <Cube>\n    <Cube time='2026-11-27'>\n      <Cube currency='USD' rate='1.0733'/>\n      <Cube currency='JPY' rate='173.92'/>\n    </Cube>\n  </Cube>\n</gesmes:Envelope>";

fn lot(ticker: &str, qty: &str, price: &str) -> LotInput {
    serde_json::from_value(json!({"ticker": ticker, "quantity": qty, "price": price})).unwrap()
}

async fn rigged(file: Reply) -> Rig {
    let r = rig(&[("/eurofxref-daily.xml", file)]).await;
    r.markets.fx_url.set(r.fake.url("/eurofxref-daily.xml")).unwrap();
    r.set(json!({"markets": {"enabled": true}}));
    seed(&r, &[100.0; 30], 120.0);
    r.markets.add_lot(lot("BTC", "2", "100")).unwrap();
    r
}

fn good() -> Reply {
    Reply::ok("text/xml", DAILY.as_bytes())
}

fn converted(r: &Rig) -> Value {
    r.markets.holdings_json()["converted"].clone()
}

#[test]
fn the_daily_file_is_read_and_everything_odd_in_it_refuses_the_whole_file() {
    let rates = parse_ecb(DAILY).unwrap();
    assert_eq!(rates.date.to_string(), "2026-11-27");
    assert_eq!(rates.per_eur.get("USD"), Some(&107_330_000));
    assert_eq!(rates.per_eur.len(), 2);
    let bad = |text: &str, want: &str| {
        let e = parse_ecb(text).unwrap_err();
        assert!(e.contains(want), "{text}: {e}");
    };
    bad(&"x".repeat(MAX_BYTES + 1), "not read");
    bad(&format!("<!DOCTYPE x [<!ENTITY a \"b\">]>{DAILY}"), "DTD");
    bad("<Cube><Cube time='2026-11-27'><Cube currency='USD' rate='1e3'/></Cube></Cube>", "not a decimal");
    bad("<Cube><Cube time='2026-11-27'><Cube currency='USD' rate='0'/></Cube></Cube>", "not a decimal");
    bad("<Cube><Cube time='2026-11-27'><Cube currency='USD' rate='-1.2'/></Cube></Cube>", "not a decimal");
    bad("<Cube><Cube time='2026-11-27'><Cube currency='usd' rate='1.2'/></Cube></Cube>", "capital letters");
    bad("<Cube><Cube time='2026-11-27'><Cube currency='USD' rate='1.2'/><Cube currency='USD' rate='1.3'/></Cube></Cube>", "twice");
    bad("<Cube><Cube time='yesterday'><Cube currency='USD' rate='1.2'/></Cube></Cube>", "not a day");
    bad("<Cube><Cube time='2026-11-27'/><Cube time='2026-11-25'><Cube currency='USD' rate='1.2'/></Cube></Cube>", "more than one day");
    bad("<Cube><Cube time='2026-11-27'></Cube></Cube>", "no rate");
    bad("<Cube><Cube currency='USD' rate='1.2'/></Cube>", "no date");
    // A rate with more than 8 decimals, a forged big number and text that is not XML at all.
    bad("<Cube><Cube time='2026-11-27'><Cube currency='USD' rate='1.123456789'/></Cube></Cube>", "not a decimal");
    bad("hello", "no date");
}

#[test]
fn a_conversion_goes_through_the_euro_keeps_the_sign_and_rounds_once() {
    let rates = parse_ecb(DAILY).unwrap();
    let hundred = 100 * 10i128.pow(16);
    assert_eq!(amount::money16(rates.convert(hundred, "USD", "EUR").unwrap()), "93.17");
    assert_eq!(amount::money16(rates.convert(hundred, "EUR", "USD").unwrap()), "107.33");
    assert_eq!(amount::money16(rates.convert(hundred, "USD", "JPY").unwrap()), "16,204.23");
    assert_eq!(amount::money16(rates.convert(-hundred, "USD", "EUR").unwrap()), "-93.17");
    assert_eq!(rates.convert(hundred, "USD", "USD").unwrap(), hundred);
    assert!(rates.convert(hundred, "CHF", "EUR").unwrap_err().contains("publishes no rate for CHF"));
    let huge = i128::MAX / 2;
    assert!(rates.convert(huge, "USD", "JPY").unwrap_err().contains("too large"));
}

#[tokio::test]
async fn it_is_off_until_the_owner_turns_it_on_and_nothing_is_fetched_before() {
    let r = rigged(good()).await;
    assert_eq!(converted(&r), Value::Null, "off: no field");
    r.markets.fx_refresh().await;
    assert!(r.fake.requests().is_empty(), "nothing is fetched while it is off");
    assert!(!r.markets.config().fx.enabled && r.markets.config().fx.currency == "EUR");
    assert!(r.markets.holdings_text().contains("No currency is converted"));
    let e = r.settings.write().unwrap().patch(json!({"markets": {"fx": {"currency": "euro"}}}));
    assert!(e.is_err(), "a currency is three capital letters");
    let e = r.settings.write().unwrap().patch(json!({"markets": {"fx": {"rate": "1.5"}}}));
    assert!(e.is_err(), "no field to type a rate in");
}

#[tokio::test]
async fn with_no_rate_yet_the_total_is_unknown_and_never_guessed() {
    let r = rigged(good()).await;
    r.set(json!({"markets": {"fx": {"enabled": true}}}));
    let c = converted(&r);
    assert_eq!((c["enabled"].as_bool(), c["total"].is_null()), (Some(true), true), "{c}");
    assert!(c["unknown"].as_str().unwrap().contains("no ECB rate has been fetched yet"), "{c}");
    assert!(r.markets.holdings_text().contains("Total in EUR: unknown"));
    // The per-currency totals are still there and unchanged.
    assert_eq!(r.markets.holdings_json()["totals"][0]["value"], "240.00");
}

#[tokio::test]
async fn a_fetched_rate_gives_the_total_with_its_date_and_the_source_is_named() {
    let r = rigged(good()).await;
    r.set(json!({"markets": {"fx": {"enabled": true}}}));
    r.markets.fx_refresh().await;
    let c = converted(&r);
    let t = &c["total"];
    // 2 BTC bought at 100 now 120: cost 200.00 USD, value 240.00 USD, gain 40.00 USD; at 1.0733 per euro.
    assert_eq!((t["currency"].as_str(), t["cost"].as_str(), t["value"].as_str(), t["gain"].as_str()), (Some("EUR"), Some("186.34"), Some("223.61"), Some("37.27")), "{c}");
    assert_eq!(t["rateDate"], "2026-11-27");
    assert_eq!(t["rates"][0], json!({"currency": "USD", "perEur": "1.0733"}));
    assert!(c["unknown"].is_null());
    let text = r.markets.holdings_text();
    assert!(text.contains("Total in EUR (calculated by KAgent from the euro reference rates of the European Central Bank of 2026-11-27, for information only)"), "{text}");
    assert!(text.contains("value 223.61"), "{text}");
    // It was one request, to the file, and a second look does not fetch again.
    r.markets.fx_refresh().await;
    assert_eq!(r.fake.requests().len(), 1);
}

#[tokio::test]
async fn an_old_rate_gives_unknown_and_a_current_one_comes_back_with_the_next_fetch() {
    let r = rigged(good()).await;
    r.set(json!({"markets": {"fx": {"enabled": true}}}));
    r.markets.fx_refresh().await;
    assert!(converted(&r)["total"].is_object());
    // Six days later the stored rate is too old (the fake still serves the same old file).
    r.advance(6 * 86_400);
    quote(&r, 120.0);
    let c = converted(&r);
    assert!(c["total"].is_null() && c["unknown"].as_str().unwrap().contains("6 days old"), "{c}");
    assert!(r.markets.holdings_text().contains("Total in EUR: unknown, the last ECB rate is of 2026-11-27"));
    // Five days is still allowed (a long weekend), six is not.
    r.advance(-86_400);
    quote(&r, 120.0);
    assert!(converted(&r)["total"].is_object());
}

#[tokio::test]
async fn a_currency_the_ecb_does_not_publish_and_the_same_currency_are_handled_without_a_guess() {
    let r = rigged(good()).await;
    r.set(json!({"markets": {"fx": {"enabled": true, "currency": "CHF"}}}));
    r.markets.fx_refresh().await;
    assert!(converted(&r)["unknown"].as_str().unwrap().contains("publishes no rate for CHF"));
    // The positions are in USD: a total in USD needs no rate at all, and says so.
    let r = rigged(Reply::ok("text/xml", b"not a file")).await;
    r.set(json!({"markets": {"fx": {"enabled": true, "currency": "USD"}}}));
    let t = &converted(&r)["total"];
    assert_eq!((t["value"].as_str(), t["rateDate"].is_null(), t["rates"].as_array().map(Vec::len)), (Some("240.00"), true, Some(0)), "{t}");
}

#[tokio::test]
async fn a_file_that_is_too_big_or_odd_is_dropped_and_not_tried_again_at_once() {
    let r = rigged(Reply::ok("text/xml", "x".repeat(MAX_BYTES * 2).as_bytes())).await;
    r.set(json!({"markets": {"fx": {"enabled": true}}}));
    r.markets.fx_refresh().await;
    assert!(r.markets.fx_rates().is_none(), "nothing was stored");
    assert!(converted(&r)["unknown"].is_string());
    r.markets.fx_refresh().await;
    assert_eq!(r.fake.requests().len(), 1, "a failure waits before the next try");
    r.advance(1801);
    r.markets.fx_refresh().await;
    assert_eq!(r.fake.requests().len(), 2);
    let r = rigged(Reply::with(500, vec![], b"down")).await;
    r.set(json!({"markets": {"fx": {"enabled": true}}}));
    r.markets.fx_refresh().await;
    assert!(r.markets.fx_rates().is_none());
}

#[test]
fn nothing_is_made_from_a_rate_dated_in_the_future() {
    let rates = Rates { date: chrono::NaiveDate::from_ymd_opt(2027, 1, 10).unwrap(), per_eur: [("USD".to_string(), 107_330_000)].into_iter().collect() };
    let totals = vec![crate::markets::holdings::Total { currency: "USD", positions: 1, counted: 1, cost: 1, value: 1, day_change: 0 }];
    let v = convert_totals(&totals, "EUR", Some(&rates), chrono::NaiveDate::from_ymd_opt(2026, 11, 26).unwrap());
    assert!(matches!(v, View::Unknown { ref why, .. } if why.contains("in the future")));
}
