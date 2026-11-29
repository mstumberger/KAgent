//! Dedupe and clusters (markets.md section 4): the same story from several feeds is one event. Pure: a normalised title as a set of
//! tokens, a similarity, a time window.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

/// Two reports of one story are at most this far apart (seconds).
pub const WINDOW: i64 = 12 * 3600;

const STOP: [&str; 38] = [
    "a", "an", "the", "and", "or", "of", "to", "in", "on", "at", "for", "by", "as", "is", "are", "was", "were", "be", "after", "amid", "over", "with", "from", "that", "this", "its", "it", "has", "have", "says", "said", "new", "us", "than", "into", "up", "out", "will",
];

/// Names that one story spells in two ways.
const CANON: [(&str, &str); 9] = [
    ("federal reserve", "fed"),
    ("interest rates", "rate"),
    ("interest rate", "rate"),
    ("basis points", "bps"),
    ("basis point", "bps"),
    ("bitcoin", "btc"),
    ("ethereum", "eth"),
    ("u.s.", "us"),
    ("per cent", "percent"),
];

/// The tokens of a title: lower case, no accents or punctuation, the names of `CANON` unified, plural endings dropped, stop words out.
pub fn tokens(title: &str) -> BTreeSet<String> {
    let mut text = title.to_lowercase();
    // 60,000 is 60000.
    let chars: Vec<char> = text.chars().collect();
    let mut cleaned = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        if *c == ',' && i > 0 && chars[i - 1].is_ascii_digit() && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()) {
            continue;
        }
        cleaned.push(*c);
    }
    text = cleaned;
    for (from, to) in CANON {
        text = text.replace(from, to);
    }
    text.split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .map(|w| w.trim_matches('.'))
        .filter(|w| w.chars().count() >= 2)
        .map(|w| if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w.to_string() })
        .filter(|w| !STOP.contains(&w.as_str()))
        .collect()
}

/// Whether two token sets are one story: Jaccard at least 0.6, or 0.5 when the shorter is wholly inside the longer (four tokens or more).
pub fn similar(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    let shorter = a.len().min(b.len());
    let j = inter / union;
    j >= 0.6 || (shorter >= 4 && inter as usize == shorter && j >= 0.5)
}

/// What the clustering knows of an event already made.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub tokens: BTreeSet<String>,
    pub ts: i64,
}

/// The event a report belongs to: the most similar of those within the window, if any is similar enough.
pub fn find(entries: &[Entry], tokens: &BTreeSet<String>, ts: i64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, e) in entries.iter().enumerate() {
        if (e.ts - ts).abs() > WINDOW || !similar(&e.tokens, tokens) {
            continue;
        }
        let score = e.tokens.intersection(tokens).count() as f64 / e.tokens.union(tokens).count() as f64;
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

/// A stable id for the event a first report started.
pub fn event_id(tokens: &BTreeSet<String>, ts: i64) -> String {
    let mut h = Sha256::new();
    for t in tokens {
        h.update(t.as_bytes());
        h.update([0]);
    }
    h.update(ts.to_be_bytes());
    let hex: String = h.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("ev_{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;

    #[test]
    fn the_same_story_in_other_words_is_one_story_and_other_stories_are_not() {
        let same = [
            ("Bitcoin falls below $60,000 as exchange halts withdrawals", "Bitcoin falls below $60,000 after exchange halts withdrawals"),
            ("Fed raises rates by 50 basis points", "Federal Reserve raises interest rates by 50 basis points"),
            ("SEC charges crypto exchange founder with fraud", "SEC charges founder of crypto exchange with fraud, says regulator"),
            ("Binance hit by $200 million hack", "Binance hit by $200 million hack: reports"),
            ("ECB holds rates steady", "ECB holds rates steady"),
        ];
        for (a, b) in same {
            assert!(similar(&tokens(a), &tokens(b)), "{a} / {b}");
        }
        let different = [
            ("Bitcoin falls below $60,000", "Bitcoin rallies above $70,000"),
            ("Fed raises rates by 50 basis points", "ECB raises rates by 25 basis points"),
            ("Nvidia earnings beat estimates", "Tesla earnings miss estimates"),
            ("Ethereum upgrade delayed", "Bitcoin ETF sees record inflows"),
            ("", "Anything"),
        ];
        for (a, b) in different {
            assert!(!similar(&tokens(a), &tokens(b)), "{a} / {b}");
        }
    }

    #[test]
    fn five_feeds_one_event_and_the_window_limits_it() {
        let titles = [
            "Exchange XYZ halts withdrawals after hack",
            "XYZ exchange halts withdrawals after hack, users report",
            "Hack at exchange XYZ: withdrawals halted",
            "Exchange XYZ halts withdrawals after a hack",
            "Crypto exchange XYZ halts withdrawals after hack",
        ];
        let mut entries: Vec<Entry> = Vec::new();
        let mut counts: Vec<usize> = Vec::new();
        for (n, t) in titles.iter().enumerate() {
            let tk = tokens(t);
            let ts = 1_000_000 + n as i64 * 600;
            match find(&entries, &tk, ts) {
                Some(i) => counts[i] += 1,
                None => {
                    entries.push(Entry { id: event_id(&tk, ts), tokens: tk, ts });
                    counts.push(1);
                }
            }
        }
        assert_eq!((entries.len(), counts[0]), (1, 5), "{entries:?}");
        // The same headline the next day is a new event.
        let tk = tokens(titles[0]);
        assert_eq!(find(&entries, &tk, 1_000_000 + 12 * HOUR + 1), None);
        assert_eq!(find(&entries, &tk, 1_000_000 + 12 * HOUR), Some(0));
    }

    #[test]
    fn ids_are_stable_and_numbers_keep_their_digits() {
        let a = tokens("Bitcoin at $60,000");
        assert!(a.contains("60000") && a.contains("btc"), "{a:?}");
        assert_eq!(event_id(&a, 5), event_id(&a, 5));
        assert_ne!(event_id(&a, 5), event_id(&a, 6));
    }
}
