use super::*;

fn p(unit: Unit, amount: &str) -> Price {
    Price::new(unit, amount, "USD").unwrap()
}

#[test]
fn amounts_parse_to_micro_units_and_print_back() {
    for (text, micro) in [("0", 0), ("0.04", 40_000), ("2", 2_000_000), ("2.5", 2_500_000), ("0.000125", 125), ("1000000", MAX_AMOUNT_MICRO)] {
        assert_eq!(parse_micro(text), Ok(micro), "{text}");
    }
    for bad in ["", ".5", "-1", "+1", "1e3", "0.0000001", "1,5", "abc", "1000000.01", "12345678", "1.2.3", " "] {
        assert!(parse_micro(bad).is_err(), "{bad} must be refused");
    }
    for (micro, text) in [(0, "0.00"), (40_000, "0.04"), (2_000_000, "2.00"), (125, "0.000125"), (1_500_000, "1.50"), (123_450, "0.12345")] {
        assert_eq!(format_micro(micro), text);
        assert_eq!(parse_micro(text), Ok(micro));
    }
}

#[test]
fn a_currency_is_three_capital_letters() {
    assert_eq!(check_currency(" EUR "), Ok("EUR".into()));
    for bad in ["eur", "EU", "EURO", "E1R", ""] {
        assert!(check_currency(bad).is_err(), "{bad}");
    }
    assert_eq!(money(80_000, "USD"), "0.08 USD");
}

#[test]
fn each_unit_is_integer_arithmetic_rounded_up() {
    let q = Quantity { images: 3, pixels: Some(3 * 1024 * 1024), millis: Some(2_001), chars: Some(1_001) };
    assert_eq!(p(Unit::Image, "0.04").cost(&q), Some(120_000));
    // 3 x 1024 x 1024 pixels = 3.145728 MP at 0.01 = 0.03145728, rounded up to the micro-unit.
    assert_eq!(p(Unit::Megapixel, "0.01").cost(&q), Some(31_458));
    // 2.001 s at 0.006 = 0.012006 exactly; 2001 ms at 0.000001 = 0.000002001 rounds up to 3 micro-units.
    assert_eq!(p(Unit::Second, "0.006").cost(&q), Some(12_006));
    assert_eq!(p(Unit::Second, "0.000001").cost(&q), Some(3));
    // 1001 characters at 0.015 per 1000 = 0.015015.
    assert_eq!(p(Unit::Kchars, "0.015").cost(&q), Some(15_015));
    assert_eq!(p(Unit::Request, "0.5").cost(&q), Some(500_000));
    assert_eq!(p(Unit::Image, "0").cost(&q), Some(0), "declared free is a price of nothing");
}

#[test]
fn a_quantity_that_is_not_known_gives_no_cost_and_a_huge_one_saturates() {
    let none = Quantity { images: 1, ..Default::default() };
    assert_eq!(p(Unit::Megapixel, "1").cost(&none), None);
    assert_eq!(p(Unit::Second, "1").cost(&none), None);
    assert_eq!(p(Unit::Kchars, "1").cost(&none), None);
    assert_eq!(p(Unit::Image, "1000000").cost(&Quantity { images: u64::MAX, ..Default::default() }), Some(i64::MAX));
}

#[test]
fn a_tool_takes_only_its_units() {
    assert!(p(Unit::Image, "1").fits("create_image") && p(Unit::Megapixel, "1").fits("create_image"));
    assert!(!p(Unit::Second, "1").fits("create_image") && !p(Unit::Image, "1").fits("create_audio"));
    assert!(p(Unit::Kchars, "1").fits("create_audio") && p(Unit::Second, "1").fits("transcribe") && p(Unit::Request, "1").fits("transcribe"));
    assert!(!p(Unit::Request, "1").fits("shell"));
}

#[test]
fn a_price_round_trips_as_text_and_refuses_unknown_fields() {
    let price: Price = serde_json::from_str(r#"{"unit":"image","amount":"0.04","currency":"USD"}"#).unwrap();
    assert_eq!(price, p(Unit::Image, "0.04"));
    assert_eq!(serde_json::to_string(&price).unwrap(), r#"{"unit":"image","amount":"0.04","currency":"USD"}"#);
    for bad in [r#"{"unit":"image","amount":"0.04","currency":"usd"}"#, r#"{"unit":"image","amount":0.04,"currency":"USD"}"#, r#"{"unit":"each","amount":"1","currency":"USD"}"#, r#"{"unit":"image","amount":"1","currency":"USD","note":"x"}"#] {
        assert!(serde_json::from_str::<Price>(bad).is_err(), "{bad}");
    }
}
