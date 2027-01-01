//! A claimed message as text for the reader (mail-watch.md section 7 rule 1). The parts, encodings and character sets are read by
//! `mail-parser`; a stranger wrote them. Here only: which part is the text, what is taken out of it, and where it is cut. An attachment
//! is one line with its name, type and size and is never opened.

use kagent_core::workflow::worktree::hides;
use mail_parser::MessageParser;
use reqwest::Url;

/// The longest subject that is kept.
pub const MAX_SUBJECT: usize = 300;
const MAX_ATTACHMENTS: usize = 20;
const MAX_NAME: usize = 100;

/// What a reader is given of a message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Text {
    pub subject: String,
    pub text: String,
    /// The text was longer and is cut.
    pub cut: bool,
    /// One line per part that is not the text: name, type, size.
    pub attachments: Vec<String>,
    /// More such parts than are listed.
    pub more_attachments: usize,
}

/// Without what hides or reorders text; a line break and a tab stay.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !hides(*c)).collect()
}

/// One line: cleaned, and at most `max` characters.
fn line(text: &str, max: usize) -> String {
    clean(text).replace(['\n', '\t'], " ").trim().chars().take(max).collect()
}

/// At most `max` bytes of `text`, ended on a character; whether something was left out.
fn cut(mut text: String, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// Read a whole message. None: it is not a message.
pub fn read(raw: &[u8], max_bytes: usize) -> Option<Text> {
    let message = MessageParser::default().parse(raw)?;
    let body = message.text_body().find(|part| part.is_text());
    let text = match body {
        // A message with HTML only: its text, through the reader of web pages. No address in it is opened.
        Some(part) if part.is_content_type("text", "html") => {
            let base = Url::parse("https://mail.invalid/").ok()?;
            crate::web::html::to_text(&part.text().unwrap_or_default(), &base).text
        }
        Some(part) => part.text().unwrap_or_default().into_owned(),
        None => String::new(),
    };
    let (text, was_cut) = cut(clean(&text).trim().to_string(), max_bytes);
    let all: Vec<String> = message
        .attachments()
        .map(|part| {
            let kind = part.content_type().map(|t| format!("{}/{}", line(t.ctype(), 40), line(t.subtype().unwrap_or("-"), 40))).unwrap_or_else(|| "unknown type".into());
            let name = part.attachment_name().map(|n| line(n, MAX_NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| "no name".into());
            format!("{name} ({kind}, {} bytes)", part.decoded_len())
        })
        .collect();
    let more_attachments = all.len().saturating_sub(MAX_ATTACHMENTS);
    Some(Text { subject: line(message.subject().unwrap_or_default(), MAX_SUBJECT), text, cut: was_cut, attachments: all.into_iter().take(MAX_ATTACHMENTS).collect(), more_attachments })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIXED: &str = concat!(
        "From: Billing <billing@example.org>\r\n",
        "Subject: =?UTF-8?Q?Ra=C4=8Dun?= 12\u{202E} for\tyou\r\n",
        "Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n",
        "--b\r\nContent-Type: text/plain; charset=iso-8859-2\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n",
        "Ra=E8un je v priponki.\r\nPla=E8ajte do petka.\r\n",
        "--b\r\nContent-Type: application/pdf; name=\"racun\u{202E}fdp.exe\"\r\nContent-Disposition: attachment\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        "JVBERi0xLjQK\r\n",
        "--b--\r\n"
    );

    #[test]
    fn the_plain_text_part_is_decoded_and_cleaned_and_an_attachment_is_one_line() {
        let t = read(MIXED.as_bytes(), 20_000).unwrap();
        assert_eq!(t.subject, "Ra\u{10d}un 12 for you");
        assert_eq!(t.text, "Ra\u{10d}un je v priponki.\nPla\u{10d}ajte do petka.");
        assert_eq!(t.attachments, vec!["racunfdp.exe (application/pdf, 9 bytes)".to_string()]);
        assert!(!t.cut && t.more_attachments == 0);
    }

    #[test]
    fn a_message_with_html_only_gives_its_text_and_runs_nothing() {
        let raw = "Subject: x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><title>T</title><script>steal()</script></head><body><p>Pay <b>now</b></p><img src=\"https://evil.example/p.png\"><a href=\"https://evil.example/x\">here</a></body></html>\r\n";
        let t = read(raw.as_bytes(), 20_000).unwrap();
        assert!(t.text.contains("Pay now") && t.text.contains("here"), "{}", t.text);
        assert!(!t.text.contains("steal") && !t.text.contains("<b>") && !t.text.contains("p.png"), "{}", t.text);
    }

    #[test]
    fn a_long_text_is_cut_on_a_character() {
        let raw = format!("Subject: x\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n", "\u{10d}".repeat(3000));
        let t = read(raw.as_bytes(), 2001).unwrap();
        assert!(t.cut && t.text.len() == 2000 && t.text.chars().all(|c| c == '\u{10d}'));
    }

    #[test]
    fn a_message_without_text_has_an_empty_text_and_many_attachments_are_counted() {
        let mut raw = String::from("Subject: files\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n");
        for i in 0..23 {
            raw.push_str(&format!("--b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"f{i}.bin\"\r\n\r\nx\r\n"));
        }
        raw.push_str("--b--\r\n");
        let t = read(raw.as_bytes(), 20_000).unwrap();
        assert_eq!((t.text.as_str(), t.attachments.len(), t.more_attachments), ("", 20, 3));
    }

    #[test]
    fn what_hides_or_reorders_text_is_taken_out() {
        let raw = "Subject: x\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPay\u{200B} me\u{202E} now\u{0007}\r\n\tthen\r\n";
        assert_eq!(read(raw.as_bytes(), 20_000).unwrap().text, "Pay me now\n\tthen");
    }

    #[test]
    fn what_is_no_message_gives_nothing() {
        assert_eq!(read(b"", 2000), None);
    }
}
