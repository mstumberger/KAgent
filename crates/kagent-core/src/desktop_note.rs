//! The arguments of `notify-send` for every desktop notification KAgent shows. A body can hold a stranger's words (a mailbox watch's
//! answer, a page's title, an alert's cause), and two things read a body as more than text:
//! - the notification server (Plasma, GNOME) reads markup in it: `<b>`, `<a href>`, `<img>`;
//! - `notify-send` itself first turns backslash escapes into characters (`\74` is `<`, `\n` a line break, `\377` a byte that is no
//!   text, after which the notification is lost).
//!
//! So a body is escaped for both, in this order, and every caller builds its arguments here.

/// `body` for a notification server that is called directly (D-Bus `Notify`): `&`, `<`, `>` as entities, so it is not read as markup.
pub fn markup_text(body: &str) -> String {
    body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `body` so that it arrives as the text it is: `&`, `<`, `>` as entities for the server, and each backslash doubled for `notify-send`.
pub fn plain_body(body: &str) -> String {
    markup_text(body).replace('\\', "\\\\")
}

/// `notify-send` for one notification of KAgent's. `--` before the title: a title that starts with `-` is text, not an option
/// (coders.md section 8.4). The title is not read as markup and not unescaped.
pub fn argv(icon: Option<&str>, urgency: &str, title: &str, body: &str) -> Vec<String> {
    let mut argv: Vec<String> = ["notify-send", "-a", "KAgent"].iter().map(|s| s.to_string()).collect();
    if let Some(icon) = icon {
        argv.extend(["-i".to_string(), icon.to_string()]);
    }
    argv.extend(["--urgency".to_string(), urgency.to_string(), "--".to_string(), title.to_string(), plain_body(body)]);
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `notify-send` makes of a body before it sends it (GLib's `g_strcompress`): `\n`, `\t`, `\b`, `\f`, `\r`, `\v`, `\"`, `\\`,
    /// up to three octal digits as one byte, and any other escaped character as itself.
    fn as_notify_send_sends(body: &str) -> Vec<u8> {
        let (bytes, mut out, mut i) = (body.as_bytes(), Vec::new(), 0);
        while i < bytes.len() {
            if bytes[i] != b'\\' || i + 1 == bytes.len() {
                out.push(bytes[i]);
                i += 1;
                continue;
            }
            i += 1;
            match bytes[i] {
                b'0'..=b'7' => {
                    let mut value = 0u32;
                    let end = (i + 3).min(bytes.len());
                    while i < end && (b'0'..=b'7').contains(&bytes[i]) {
                        value = value * 8 + u32::from(bytes[i] - b'0');
                        i += 1;
                    }
                    out.push(value as u8);
                    continue;
                }
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'r' => out.push(b'\r'),
                b'v' => out.push(11),
                other => out.push(other),
            }
            i += 1;
        }
        out
    }

    #[test]
    fn a_body_arrives_at_the_notification_server_as_the_text_it_is() {
        // The model of `notify-send` itself: an octal escape is a character, which is the hole.
        assert_eq!(as_notify_send_sends(r#"\74a href="https://evil.example"\76here\74/a\76"#), br#"<a href="https://evil.example">here</a>"#);
        for body in [r#"\74a href="https://evil.example"\76here\74/a\76"#, r"\377 and the rest", r"C:\new\table", "<b>bold</b> & <img src=x>", r"a \\ b", r"ends with \", "two\nlines"] {
            let sent = as_notify_send_sends(&plain_body(body));
            let text = String::from_utf8(sent).unwrap_or_else(|_| panic!("a byte that is no text would lose the notification: {body}"));
            assert!(!text.contains('<') && !text.contains('>'), "no markup reaches the server: {text}");
            // The server turns the entities back: the owner reads the body as it was written.
            assert_eq!(text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"), body);
        }
    }

    #[test]
    fn the_title_follows_two_dashes_and_the_icon_is_optional() {
        assert_eq!(argv(None, "normal", "-t 1", "a<b"), ["notify-send", "-a", "KAgent", "--urgency", "normal", "--", "-t 1", "a&lt;b"]);
        assert_eq!(argv(Some("dialog-warning"), "critical", "T", r"x\y")[3..], ["-i", "dialog-warning", "--urgency", "critical", "--", "T", r"x\\y"]);
    }
}
