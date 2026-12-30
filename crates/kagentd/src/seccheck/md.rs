//! A stored word of a finding as Markdown (security-checks.md sections 20.2 and 20.4, rule E5): one line in a code span, which makes no
//! link, image, HTML, table or heading. A backtick cannot be in it, so nothing can close the span early.

use crate::net::guard::clean;

/// The most of one value that is written out.
pub const VALUE: usize = 1000;

pub fn code(text: &str) -> String {
    let one = clean::line(text, VALUE);
    if one.is_empty() {
        "-".into()
    } else {
        format!("`{one}`")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_stays_in_its_span() {
        assert_eq!(code("a`b\n# c"), "`a'b # c`");
        assert_eq!(code(""), "-");
    }
}
