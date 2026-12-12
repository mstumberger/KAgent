use super::*;

const USD: i64 = 1_000_000;

/// The owner's numbers (plans/token-costs.md section 5): ask over 0.20, 2.00 per conversation per day, 5.00 per day.
fn caps() -> Caps {
    Caps { currency: "USD".into(), ask_per_request: Some(USD / 5), per_conversation_per_day: Some(2 * USD), per_day: Some(5 * USD) }
}

fn j(caps: &Caps, estimate: i64, spent: Spent) -> Judge<'_> {
    Judge { caps, estimate, spent, attended: true, cover: None, wrapping: false }
}

#[test]
fn a_cheap_request_is_sent_and_one_over_the_line_asks_or_stops_unattended() {
    let c = caps();
    assert_eq!(judge(&j(&c, USD / 10, Spent::default())), Verdict::Send);
    assert_eq!(judge(&j(&c, USD / 5, Spent::default())), Verdict::Send, "at the line is not over it");
    assert_eq!(judge(&j(&c, USD / 5 + 1, Spent::default())), Verdict::Ask);
    assert_eq!(judge(&Judge { attended: false, ..j(&c, USD / 2, Spent::default()) }), Verdict::StopUnattended, "nobody to ask: it stops, it never waits");
}

#[test]
fn a_send_covers_three_times_its_estimate_then_asks_again() {
    // The caps are high here: only the ask line is tested.
    let c = Caps { per_conversation_per_day: Some(100 * USD), per_day: Some(100 * USD), ..caps() };
    let cover = Some(COVER_TIMES * (USD / 2));
    let spent = Spent::default();
    assert_eq!(judge(&Judge { cover, ..j(&c, USD / 2, spent) }), Verdict::Send);
    assert_eq!(judge(&Judge { cover, ..j(&c, 3 * USD / 2, spent) }), Verdict::Send, "up to three times");
    assert_eq!(judge(&Judge { cover, ..j(&c, 3 * USD / 2 + 1, spent) }), Verdict::Ask, "beyond that it asks again");
}

#[test]
fn each_cap_stops_the_request_that_would_pass_it_and_wraps_the_one_before() {
    let c = caps();
    // Per conversation: 1.90 spent, a request of 0.15 passes 2.00.
    assert_eq!(judge(&j(&c, 150_000, Spent { conversation: 1_900_000, day: 1_900_000 })), Verdict::Stop(Cap::Conversation));
    // 1.75 spent: 0.15 fits, a second of its size would not: this one is the last.
    assert_eq!(judge(&j(&c, 150_000, Spent { conversation: 1_750_000, day: 1_750_000 })), Verdict::Wrap(Cap::Conversation));
    assert_eq!(judge(&Judge { wrapping: true, ..j(&c, 150_000, Spent { conversation: 1_750_000, day: 1_750_000 }) }), Verdict::Send, "the last request itself is sent");
    assert_eq!(judge(&j(&c, 150_000, Spent { conversation: 1_700_000, day: 1_700_000 })), Verdict::Send, "two that end exactly at the cap fit");
    // Per day: this conversation spent little, the day much.
    assert_eq!(judge(&j(&c, 150_000, Spent { conversation: 0, day: 4_900_000 })), Verdict::Stop(Cap::Day));
    assert_eq!(judge(&j(&c, 150_000, Spent { conversation: 0, day: 4_750_000 })), Verdict::Wrap(Cap::Day));
    // A cap wins over the card: a request that passes it is never asked about.
    assert_eq!(judge(&j(&c, USD, Spent { conversation: 1_500_000, day: 1_500_000 })), Verdict::Stop(Cap::Conversation));
    // A rule that is off is off.
    let off = Caps { currency: "USD".into(), ask_per_request: None, per_conversation_per_day: None, per_day: None };
    assert_eq!(judge(&j(&off, 100 * USD, Spent { conversation: 99 * USD, day: 99 * USD })), Verdict::Send);
}

#[test]
fn the_words_say_which_cap_what_was_spent_and_where_to_raise_it() {
    let c = caps();
    let spent = Spent { conversation: 1_900_000, day: 3_000_000 };
    let stop = stop_text(Cap::Conversation, &c, spent, 150_000);
    assert!(stop.contains("2.00 USD per conversation per day") && stop.contains("1.90 USD spent today") && stop.contains("Settings -> Usage"), "{stop}");
    let day = stop_text(Cap::Day, &c, spent, 150_000);
    assert!(day.contains("5.00 USD per day") && day.contains("3.00 USD spent today"), "{day}");
    assert_eq!(card_text(250_000, "anthropic::claude-fable-5-2", 2_000_000, "USD"), "This request sends about 250,000 tokens to anthropic::claude-fable-5-2: about 2.00 USD. ");
    let note = wrap_note(Cap::Day, &c, spent);
    assert_eq!(note.via, Via::Note);
    assert!(note.content.starts_with(HEADER) && note.content.contains("Make no more tool calls"));
    assert!(unattended_text(250_000, "m", 2_000_000, &c).contains("0.20 USD a request"));
    assert!(cancel_text(250_000, "m", 2_000_000, "USD", Some("too much")).contains("cancelled") && cancel_text(1, "m", 1, "USD", None).ends_with("USD)."));
}

#[test]
fn money_and_numbers_read_well() {
    assert_eq!(money(2_040_000, "USD"), "2.04 USD");
    assert_eq!(money(0, "EUR"), "0.00 EUR");
    assert_eq!(money(4_000, "USD"), "under 0.01 USD");
    assert_eq!(money(15_000, "USD"), "0.02 USD", "to the nearest cent");
    assert_eq!(thousands(250_000), "250,000");
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1_234_567), "1,234,567");
    assert_eq!(input_cost(250_000, 8 * USD), 2 * USD);
    assert_eq!(input_cost(1, 100_000), 1, "a part of a micro-unit rounds up");
}
