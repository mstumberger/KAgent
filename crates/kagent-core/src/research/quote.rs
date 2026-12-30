//! Is a quote on its page (research.md section 3)? Pure. The page and the quote get the same changes (white space, typographic quotes and
//! dashes, hidden characters), and what is given back are the page's own characters, never the model's.

/// A quote's length in characters.
pub const MIN_QUOTE: usize = 20;
pub const MAX_QUOTE: usize = 300;

/// `text` made plain, and for each byte of it the byte of `text` it came from (one more at the end: the length).
struct Plain {
    text: String,
    from: Vec<usize>,
}

fn plain_char(c: char) -> Option<char> {
    Some(match c {
        '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' => return None,
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{AB}' | '\u{BB}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        c if c.is_whitespace() => ' ',
        c => c,
    })
}

fn plain(text: &str) -> Plain {
    let mut out = Plain { text: String::with_capacity(text.len()), from: Vec::with_capacity(text.len() + 1) };
    for (at, c) in text.char_indices() {
        let Some(c) = plain_char(c) else { continue };
        if c == ' ' && (out.text.is_empty() || out.text.ends_with(' ')) {
            continue;
        }
        out.text.push(c);
        out.from.extend(std::iter::repeat_n(at, c.len_utf8()));
    }
    out.from.push(text.len());
    out
}

/// Does the place `at..end` of `text` cut a word or a number? "grew by 5" is not a quote of "grew by 50" nor of "grew by 5.2".
fn cuts(text: &str, at: usize, end: usize) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let (mut before, mut after) = (text[..at].chars().rev(), text[end..].chars());
    let (first, last) = (text[at..end].chars().next(), text[at..end].chars().next_back());
    let (b, a) = (before.next(), after.next());
    let point = |c: Option<char>| matches!(c, Some('.' | ','));
    (word(first) && word(b))
        || (word(last) && word(a))
        || (digit(first) && ((point(b) && digit(before.next())) || b == Some('-')))
        || (digit(last) && ((point(a) && digit(after.next())) || a == Some('%')))
}

/// Finds quotes in one page: the page is made plain once.
pub struct Finder<'a> {
    page: &'a str,
    plain: Plain,
}

impl<'a> Finder<'a> {
    pub fn new(page: &'a str) -> Self {
        Self { page, plain: plain(page) }
    }

    /// The page's own words at the place of `quote`; none when they are not there, or when the quote is too short or too long.
    pub fn find(&self, quote: &str) -> Option<String> {
        let wanted = plain(quote).text;
        let wanted = wanted.trim();
        // A model likes to put its quote in quotation marks.
        let bare = wanted.strip_prefix('"').and_then(|w| w.strip_suffix('"')).map(str::trim);
        self.place(wanted).or_else(|| self.place(bare?))
    }

    fn place(&self, wanted: &str) -> Option<String> {
        if !(MIN_QUOTE..=MAX_QUOTE).contains(&wanted.chars().count()) {
            return None;
        }
        let text = &self.plain.text;
        let mut start = 0;
        while let Some(at) = text[start..].find(wanted).map(|i| i + start) {
            let end = at + wanted.len();
            if !cuts(text, at, end) {
                // The end is where the last character of the quote ends on the page, not where the next one begins.
                let last = self.plain.from[end - 1];
                let last_len = self.page[last..].chars().next().map_or(0, char::len_utf8);
                return Some(self.page[self.plain.from[at]..last + last_len].to_string());
            }
            start = at + text[at..].chars().next().map_or(1, char::len_utf8);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(page: &str, quote: &str) -> Option<String> {
        Finder::new(page).find(quote)
    }

    #[test]
    fn a_quote_is_found_and_given_back_as_the_page_has_it() {
        let page = "Intro.\nThe  bridge\u{A0}was opened in 1932 \u{2013} \u{201C}a won\u{AD}der\u{201D} of its time.";
        assert_eq!(find(page, "The bridge was opened in 1932 - \"a wonder\"").as_deref(), Some("The  bridge\u{A0}was opened in 1932 \u{2013} \u{201C}a won\u{AD}der\u{201D}"));
        assert_eq!(find(page, "\"The bridge was opened in 1932\"").as_deref(), Some("The  bridge\u{A0}was opened in 1932"));
    }

    #[test]
    fn what_is_not_there_is_not_found() {
        let page = "The bridge was opened in 1932. Later it was closed for repairs in 1988.";
        for quote in [
            "The bridge was opened in 1933.",
            "the bridge was opened in 1932.",
            "The bridge was opened ... closed for repairs",
            "The bridge was opened in 1932. it was closed for repairs",
            "The bridge",
            "",
        ] {
            assert_eq!(find(page, quote), None, "{quote}");
        }
        let long = "a word ".repeat(60);
        assert_eq!(find(&long, long.trim()), None, "too long");
    }

    #[test]
    fn a_quote_never_cuts_a_word_or_a_number() {
        assert_eq!(find("The price of it all grew by 50 last year", "price of it all grew by 5"), None);
        assert_eq!(find("The price of it all grew by 5.2 last year", "price of it all grew by 5"), None);
        assert_eq!(find("The price of it all grew by 5% last year", "price of it all grew by 5"), None);
        assert_eq!(find("It was 1,250 people who came there", "250 people who came there"), None);
        assert_eq!(find("It was -12 degrees in the morning there", "12 degrees in the morning"), None);
        assert_eq!(find("Many unhappy people lived in the town", "happy people lived in the town"), None);
        let twice = "The price of it all grew by 50, then the price of it all grew by 5.";
        assert_eq!(find(twice, "price of it all grew by 5").as_deref(), Some("price of it all grew by 5"), "the second place fits");
    }

    #[test]
    fn letters_of_more_than_one_byte() {
        let page = "Včeraj je župan odprl čisto nov most čez reko. 橋は一九三二年に開通しました、とても長い橋です。";
        assert_eq!(find(page, "župan odprl čisto nov most čez reko").as_deref(), Some("župan odprl čisto nov most čez reko"));
        assert_eq!(find(page, "橋は一九三二年に開通しました、とても長い橋です。").as_deref(), Some("橋は一九三二年に開通しました、とても長い橋です。"));
    }
}
