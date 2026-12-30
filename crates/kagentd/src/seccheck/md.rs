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

/// Text of several lines as an indented code block: every line is indented, so none of it can leave the block. A lone CR ends a line in
/// Markdown, so it is taken as one here too. The block must follow a blank line after a plain paragraph, never a list item.
pub fn block(text: &str) -> String {
    let one_ending = text.replace("\r\n", "\n").replace('\r', "\n");
    one_ending.split('\n').map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_stays_in_its_span_and_a_text_in_its_block() {
        assert_eq!(code("a`b\n# c"), "`a'b # c`");
        assert_eq!(code(""), "-");
        assert_eq!(block("x\r```\r\n<b>\n\n![i](http://e)"), "    x\n    ```\n    <b>\n    \n    ![i](http://e)");
    }
}
