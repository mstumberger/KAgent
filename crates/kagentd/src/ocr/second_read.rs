//! The Slovenian second read keeps the better reading (ocr.md section 10.2): Tesseract's page replaces OCRia's unless it looks worse.

use super::Page;

/// Non-whitespace characters of a text.
pub fn non_space_chars(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// `first` is OCRia's reading, `again` Tesseract's. Tesseract's page is returned (with its note) unless, in this order: it has no letter,
/// it has under half the characters of OCRia's, or it is unsure while OCRia was sure. Then OCRia's page is kept with a note that says why.
pub fn choose(first: Page, again: Page) -> Page {
    let reason = if !again.text.chars().any(char::is_alphabetic) {
        Some("Tesseract read no text")
    } else if non_space_chars(&again.text) * 2 < non_space_chars(&first.text) {
        Some("Tesseract read less than half of it")
    } else if again.low_confidence && !first.low_confidence {
        Some("Tesseract was unsure of it")
    } else {
        None
    };
    match reason {
        None => Page { note: Some("read again with Tesseract because the text looks Slovenian".into()), ..again },
        Some(why) => Page {
            note: Some(format!("the text looks Slovenian and Tesseract read it again, but its reading looked worse ({why}), so OCRia's is kept: \u{10d}, \u{161} and \u{17e} may be wrong")),
            ..first
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(engine: &str, text: &str, low: bool) -> Page {
        Page { text: text.into(), markdown: None, lines: Vec::new(), width: 10.0, height: 10.0, engine: engine.into(), ms: 0, low_confidence: low, note: None }
    }

    const LONG: &str = "Kdo je v\u{10d}eraj kuhal \u{10d}aj iz \u{161}ipka";

    #[test]
    fn tesseract_wins_when_it_reads_as_much_and_is_sure() {
        let got = choose(page("ocria", LONG, false), page("tesseract", LONG, false));
        assert_eq!(got.engine, "tesseract");
        assert_eq!(got.note.as_deref(), Some("read again with Tesseract because the text looks Slovenian"));
    }

    #[test]
    fn a_tesseract_reading_with_no_letters_keeps_ocrias() {
        let got = choose(page("ocria", LONG, false), page("tesseract", "12 34 -- 5678 9012 3456 7890 1234", false));
        assert_eq!(got.engine, "ocria");
        assert!(got.note.unwrap().contains("Tesseract read no text"));
    }

    #[test]
    fn a_tesseract_reading_under_half_as_long_keeps_ocrias() {
        // 28 non-space characters against 40: 28 * 2 >= 40 is fine; 19 * 2 < 40 is not.
        let first = page("ocria", &"abcdefgh ".repeat(5), false);
        assert_eq!(non_space_chars(&first.text), 40);
        assert_eq!(choose(first.clone(), page("tesseract", "abcdefghabcdefghabcd", false)).engine, "tesseract", "exactly half is kept");
        let got = choose(first, page("tesseract", "abcdefghabcdefghabc", false));
        assert_eq!(got.engine, "ocria");
        assert!(got.note.unwrap().contains("less than half"));
    }

    #[test]
    fn an_unsure_tesseract_keeps_a_sure_ocria() {
        let got = choose(page("ocria", LONG, false), page("tesseract", LONG, true));
        assert_eq!(got.engine, "ocria");
        assert!(got.note.unwrap().contains("Tesseract was unsure of it"));
    }

    #[test]
    fn both_unsure_tesseract_still_wins() {
        assert_eq!(choose(page("ocria", LONG, true), page("tesseract", LONG, true)).engine, "tesseract");
    }

    #[test]
    fn the_kept_reading_says_why_in_its_note() {
        let got = choose(page("ocria", LONG, false), page("tesseract", "", false));
        assert_eq!(got.text, LONG);
        assert_eq!(
            got.note.as_deref(),
            Some("the text looks Slovenian and Tesseract read it again, but its reading looked worse (Tesseract read no text), so OCRia's is kept: \u{10d}, \u{161} and \u{17e} may be wrong")
        );
    }
}
