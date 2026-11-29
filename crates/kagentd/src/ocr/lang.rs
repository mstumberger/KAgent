//! "Looks Slovenian" (ocr.md section 10.2): the one rule that sends a text to Tesseract's `slv` data.

/// The least text that is judged.
const MIN_CHARS: usize = 20;
/// Common Slovenian words. `in` and `so` are left out: an English screenshot is full of them.
const WORDS: &[&str] = &[
    "je", "za", "na", "se", "da", "ki", "pri", "kot", "ali", "tudi", "bo", "bil", "sem", "kaj", "ker", "lahko", "ni", "smo", "ste", "iz", "od", "tem", "kako", "zakaj", "kje", "vse", "med", "pa", "saj", "ampak",
];

/// At least two of the letters c-caron, s-caron, z-caron (either case), or at least three words of the list, in a text of 20 or more characters.
pub fn looks_slovenian(text: &str) -> bool {
    if text.chars().count() < MIN_CHARS {
        return false;
    }
    let carons = text.chars().filter(|c| matches!(c, 'č' | 'š' | 'ž' | 'Č' | 'Š' | 'Ž')).count();
    if carons >= 2 {
        return true;
    }
    let lower = text.to_lowercase();
    lower.split(|c: char| !c.is_alphabetic()).filter(|w| WORDS.contains(w)).count() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_letters_with_a_caron_are_enough() {
        assert!(looks_slovenian("Čez noč je zapadlo petnajst centimetrov"));
        assert!(looks_slovenian("ŠŽ and then some more text here"));
        assert!(!looks_slovenian("only one š in this long enough line"), "one letter is not enough");
    }

    #[test]
    fn three_common_words_are_enough_without_a_caron() {
        assert!(looks_slovenian("ali bo kot pri nas lahko tako ostane"));
        assert!(!looks_slovenian("ali bo xxxxxxxxxxxxxxxxxxxxxxxxx"), "two words");
    }

    #[test]
    fn english_text_is_not_slovenian_and_a_short_text_is_not_judged() {
        assert!(!looks_slovenian("The files in the list are so many that we do not know what to do"));
        assert!(!looks_slovenian("Čez noč je"), "under 20 characters");
        assert!(!looks_slovenian(""));
        assert!(!looks_slovenian("cargo build --release  Compiling kagentd v0.0.3 (/home/me/KAgent)"));
    }

    #[test]
    fn words_are_whole_and_any_case() {
        assert!(looks_slovenian("JE ZA NA the rest of the screen is English words"));
        assert!(!looks_slovenian("jesen zaslon nazaj sedem davek kitara prijatelj"), "prefixes of words are not words");
    }
}
