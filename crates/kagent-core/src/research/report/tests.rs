use super::*;

fn source(host: &str) -> Source {
    Source { url: format!("https://{host}/a"), host: host.into(), title: format!("Page of {host}"), read_at: chrono::DateTime::UNIX_EPOCH, sha256: "00".into(), cut: false }
}

fn claim(source: usize, sub_question: usize, quote: &str) -> Claim {
    Claim { source, sub_question, text: "a claim".into(), quote: quote.into() }
}

fn gathered() -> Gathered {
    Gathered {
        question: "When was it built?".into(),
        sub_questions: vec!["When?".into(), "By whom?".into()],
        claims: vec![claim(0, 0, "The bridge was opened in 1932 for 1,250 people."), claim(1, 0, "It opened in 1933, says the city.")],
        sources: vec![source("a.example.com"), source("b.org")],
        ..Default::default()
    }
}

fn point(text: &str, claims: &[usize]) -> Point {
    Point { text: text.into(), claims: claims.to_vec(), not_in_source: Vec::new() }
}

fn one(points: Vec<Point>) -> Draft {
    Draft { answer: Vec::new(), findings: vec![Section { title: "Age".into(), points }], disagree: Vec::new() }
}

#[test]
fn numbers_are_the_same_however_they_are_written() {
    let n = |t: &str| numbers(t).into_iter().collect::<Vec<_>>();
    assert_eq!(n("1,250 and 1.250 and 1 250 and 1\u{202F}250"), ["1250"]);
    assert_eq!(n("5.2 or 5,2"), ["5.2"]);
    assert_eq!(n("1,234.5"), ["1234.5"]);
    assert_eq!(n("in 2020 100 people"), ["100", "2020"]);
    assert_eq!(n("B12, 3 of 4."), ["12", "3", "4"]);
    assert!(n("none").is_empty());
}

#[test]
fn a_statement_needs_a_claim_that_exists() {
    let r = finish(one(vec![point("It opened in 1932.", &[1, 1, 7]), point("It is lovely.", &[9]), point("It is old.", &[])]), gathered());
    assert_eq!(r.findings[0].points, [point("It opened in 1932.", &[1])]);
    assert!(r.open.contains(&"No source: It is lovely.".into()) && r.open.contains(&"No source: It is old.".into()));
    assert!(r.open.contains(&"Nothing found for: By whom?".into()) && !r.open.iter().any(|o| o.contains("When?")));
    assert!(r.open.contains(&"1 of 1 findings rest on one site only.".into()));
}

#[test]
fn a_number_that_is_not_quoted_is_marked() {
    let r = finish(one(vec![point("1 250 people came in 1934.", &[1]), point("In 1932 or 1933.", &[1, 2])]), gathered());
    assert_eq!(r.findings[0].points[0].not_in_source, ["1934"]);
    assert!(r.findings[0].points[1].not_in_source.is_empty());
    assert!(r.open.contains(&"1 statement has a number that is not in the quoted words.".into()) && r.open.contains(&"1 of 2 findings rest on one site only.".into()));
    assert!(r.markdown().contains("\\[1\\] (not in the source: 1934)"));
}

#[test]
fn the_only_addresses_are_the_sources() {
    let mut g = gathered();
    g.claims[0].quote = "See <img src=x> and [this](x) in 1932".into();
    g.sources[0].title = "A\n# title <script>".into();
    let text = "Open ![x](https://evil.org/?q=secret) or www.evil.org or [here](//evil.org) <b>now</b>\n# Big";
    let r = finish(one(vec![point(text, &[1])]), g);
    let file = r.markdown();
    assert!(!file.contains("evil.org"), "{file}");
    assert!(!file.contains(" <b>") && !file.contains(" <script") && !file.contains(" <img") && !file.contains("\n# Big") && !file.contains("\n# title"), "{file}");
    assert!(file.contains("<https://a.example.com/a>") && file.ends_with(&format!("{CHECKED}\n")));
}

#[test]
fn what_was_lost_is_said() {
    let mut g = gathered();
    g.lost_quotes = 3;
    g.sources[1].cut = true;
    g.notes = vec!["Not read: x.org (a human check)".into()];
    let r = finish(Draft::default(), g);
    for says in ["3 claims were dropped", "Only the first part was read of: Page of b.org", "Not read: x.org"] {
        assert!(r.open.iter().any(|o| o.contains(says)), "{says}: {:?}", r.open);
    }
    let empty = finish(Draft::default(), Gathered { question: "x".into(), ..Default::default() });
    assert!(empty.markdown().contains("Nothing was left open."));
}

/// The marks of a statement are its `claims`: one the model wrote into the sentence is no mark and no number of the sentence.
#[test]
fn a_citation_mark_in_a_sentence_is_taken_out() {
    let r = finish(one(vec![point("It opened in 1932 [9] [1].", &[1]), point("[7] Old [1, 9], they say [x] of a[b] [ ].", &[2]), point("[9]", &[1]), point("A range [7-9] and [7\u{2013}9] too.", &[2])]), gathered());
    assert_eq!(r.findings[0].points, [point("It opened in 1932.", &[1]), point("Old, they say [x] of a[b] [ ].", &[2]), point("A range and too.", &[2])]);
    assert!(!r.markdown().replace("1932", "").replace("1933", "").replace("1970", "").contains(['9', '7']), "{}", r.markdown());
    assert!(!r.open.iter().any(|o| o.contains("a number that is not in the quoted words")), "{:?}", r.open);
    let none = finish(one(vec![point("It is lovely [9].", &[9])]), gathered());
    assert!(none.open.contains(&"No source: It is lovely.".into()), "{:?}", none.open);
}

/// The numbers of a sentence that no quote holds are found before the redactor runs: a secret with digits must not stand there in pieces.
#[test]
fn a_secret_with_digits_is_in_no_list_of_numbers_that_are_not_in_the_source() {
    const SECRET: &str = "tok-4471-9982";
    let redact = |t: &str| t.replace(SECRET, "[REDACTED]");
    let mut g = gathered();
    g.sources[0].url = format!("https://a.example.com/a?key={SECRET}");
    let draft = one(vec![point(&format!("The key {SECRET} opened it in 1932."), &[1]), point("It had 88 doors in 1932.", &[1])]);
    let raw = finish(draft, g);
    assert!(raw.findings[0].points[0].not_in_source.iter().any(|n| SECRET.contains(n.as_str())), "the case is real: {:?}", raw.findings[0].points);
    assert!(raw.open.iter().any(|o| o.starts_with("2 statements have")), "{:?}", raw.open);
    let r = raw.redacted(&redact);
    assert!(r.findings[0].points[0].not_in_source.is_empty(), "{:?}", r.findings[0].points[0]);
    // A number that is really not in the source stays marked, and the line counts what is left.
    assert_eq!(r.findings[0].points[1].not_in_source, ["88"]);
    assert!(r.open.iter().any(|o| o.starts_with("1 statement has")) && !r.open.iter().any(|o| o.starts_with("2 statements")), "{:?}", r.open);
    let (file, stored) = (r.markdown(), serde_json::to_string(&r).unwrap());
    for piece in [SECRET, "4471", "9982"] {
        assert!(!file.contains(piece) && !stored.contains(piece), "{piece}: {file}");
    }
    // With nothing left the line goes.
    let only = finish(one(vec![point(&format!("The key {SECRET} opened it in 1932."), &[1])]), gathered()).redacted(&redact);
    assert!(!only.open.iter().any(|o| o.contains("not in the quoted words")), "{:?}", only.open);
    // A sentence of the model's that ends in the words of the count line is not taken for it: it stays, and the real line is made anew.
    const MODELS: &str = "No source: nobody says whether the ledger holds a number that is not in the quoted words.";
    let mut raw = finish(one(vec![point(&format!("The key {SECRET} opened it in 1932."), &[1]), point("It had 88 doors in 1932.", &[1])]), gathered());
    raw.open.insert(0, MODELS.into());
    let r = raw.redacted(&redact);
    assert_eq!(r.open.iter().filter(|o| o.contains("not in the quoted words")).map(String::as_str).collect::<Vec<_>>(), [MODELS, "1 statement has a number that is not in the quoted words."]);
}
