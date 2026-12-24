//! Text from the Hub and the viewer is untrusted data (datasets.md section 7.4): what is kept goes through `clean_text` (controls and bidi
//! controls removed), what is shown goes through `escaped` (the same characters written as `\u{XXXX}`, never removed silently). Both cut at
//! a character boundary.

/// A character the rows and the card never keep: NUL and the other C0 controls except `\n` and `\t`, DEL, the C1 controls, and the bidi
/// controls U+202A to U+202E and U+2066 to U+2069.
pub fn hidden(c: char) -> bool {
    let n = c as u32;
    (n < 0x20 && c != '\n' && c != '\t') || n == 0x7f || (0x80..=0x9f).contains(&n) || (0x202a..=0x202e).contains(&n) || (0x2066..=0x2069).contains(&n)
}

/// `text` without the hidden characters.
pub fn clean_text(text: &str) -> String {
    text.chars().filter(|c| !hidden(*c)).collect()
}

/// `text` cleaned and cut to at most `max` characters.
pub fn clean_cut(text: &str, max: usize) -> String {
    clean_text(text).chars().take(max).collect()
}

/// `text` with every hidden character written as `\u{XXXX}` (a preview shows what is there), and whether it was cut at `max` characters.
pub fn escaped(text: &str, max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut n = 0;
    for c in text.chars() {
        if n >= max {
            return (out, true);
        }
        if hidden(c) {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            out.push(c);
        }
        n += 1;
    }
    (out, false)
}
