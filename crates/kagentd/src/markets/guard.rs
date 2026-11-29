//! The boundary of markets.md section 1 as code: the words KAgent does not use ("will", "should buy", "should sell", "safe", "guaranteed") are
//! checked on the text it produces, and every text that touches a decision ends with what it is based on and "Not advice.". Text of a source
//! (a headline) is always quoted between `“` and `”`; the check skips quoted spans, because those are the sources' words, not KAgent's.

/// The words and phrases that never appear in a text KAgent makes.
pub const FORBIDDEN: [&str; 5] = ["will", "should buy", "should sell", "safe", "guaranteed"];

/// The text without its quoted spans.
pub fn unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '\u{201c}' => depth += 1,
            '\u{201d}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn has_phrase(lower: &str, phrase: &str) -> bool {
    lower.match_indices(phrase).any(|(i, _)| {
        let before = lower[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = lower[i + phrase.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

/// The forbidden words found in KAgent's own words of `text`.
pub fn forbidden(text: &str) -> Vec<&'static str> {
    let lower = unquoted(text).to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    FORBIDDEN.iter().copied().filter(|w| has_phrase(&lower, w)).collect()
}

/// A source's words, quoted. Quote marks inside are made plain so nothing can close the quote early.
pub fn quote(text: &str) -> String {
    let flat: String = text.chars().map(|c| if matches!(c, '\u{201c}' | '\u{201d}') { '"' } else { c }).collect();
    format!("\u{201c}{}\u{201d}", flat.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub const NOT_ADVICE: &str = "Not advice.";

/// The text as it may go out: a line that holds a forbidden word is left out, and the last line says what it is based on.
pub fn seal(text: &str, basis: &str) -> String {
    let kept: Vec<&str> = text.lines().filter(|l| forbidden(l).is_empty()).collect();
    if kept.len() < text.lines().count() {
        tracing::warn!("markets: a line with a forbidden word was left out of a text");
    }
    let body = kept.join("\n");
    let body = body.trim_end();
    let basis = basis.trim().trim_end_matches('.');
    let footer = if forbidden(basis).is_empty() { format!("Based on: {basis}. {NOT_ADVICE}") } else { format!("Based on: the sources above. {NOT_ADVICE}") };
    format!("{body}\n{footer}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forbidden_words_are_found_in_kagents_words_and_not_in_a_quoted_headline() {
        for bad in ["Prices will rise", "You should buy now", "You Should Sell", "It is safe", "A guaranteed gain", "WILL", "it won't matter. It will."] {
            assert!(!forbidden(bad).is_empty(), "{bad}");
        }
        for fine in ["Prices rose 3 %", "safety first is not a word on the list", "Willow Creek", "unsafe", "the sources: \u{201c}Fed will cut rates\u{201d} and more", "\u{201c}It is safe\u{201d} says the CEO; BTC -3 %", "free will"] {
            assert_eq!(forbidden(fine).len(), usize::from(fine == "free will"), "{fine}");
        }
        assert_eq!(forbidden("Nested \u{201c}a \u{201c}will\u{201d} b will\u{201d} done"), Vec::<&str>::new());
    }

    #[test]
    fn quoting_cannot_be_closed_early() {
        let q = quote("He said \u{201d} and then will \u{201c} buy");
        assert_eq!(unquoted(&q), "", "{q}");
        assert!(forbidden(&format!("{q} rose")).is_empty());
    }

    #[test]
    fn seal_ends_with_basis_and_not_advice_and_drops_a_bad_line() {
        let out = seal("Market alert: \u{201c}Fed will cut\u{201d}\nThis will go up\nBTC -3 %", "2 sources (BBC, CNBC)");
        assert_eq!(out, "Market alert: \u{201c}Fed will cut\u{201d}\nBTC -3 %\nBased on: 2 sources (BBC, CNBC). Not advice.");
        assert!(forbidden(&out).is_empty());
        let odd = seal("x", "it is safe");
        assert!(odd.ends_with("Based on: the sources above. Not advice."), "{odd}");
    }
}
