//! The head of a request as it came (remote.md section 8.2), judged before the HTTP library reads a byte of it. The library is kinder than
//! the spec: it takes line ends without a carriage return, drops a second `Content-Length` and cuts a fragment. Here such a head is
//! refused, so that the text that was judged is the text that is forwarded. SECURITY: whatever is not understood is refused.

use hyper::StatusCode;

use crate::answer::Refused;
use crate::target;

/// The most bytes of the request line, without its line end.
pub const MOST_LINE: usize = 8 * 1024;
/// The most bytes of all header lines, their line ends counted.
pub const MOST_HEADERS: usize = 16 * 1024;
/// The HTTP library takes no more.
const MOST_LINES: usize = 100;
/// More than a whole head of the largest size.
pub const MOST_HEAD: usize = MOST_LINE + MOST_HEADERS + 4;

const TOO_LARGE: Refused = Refused::new(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE, "too_large", "the request line or the headers are too large");
const MALFORMED: Refused = Refused::bad("this is no HTTP/1.1 request");

/// A head that is still arriving.
#[derive(Default)]
pub struct Head {
    bytes: Vec<u8>,
    /// How far the end was looked for.
    looked: usize,
    /// Where the request line ends.
    line: Option<usize>,
}

impl Head {
    /// Take what arrived. `Ok(Some)`: the head is whole and right; the bytes are it and whatever came after it.
    pub fn take(&mut self, more: &[u8]) -> Result<Option<Vec<u8>>, Refused> {
        self.bytes.extend_from_slice(more);
        let from = self.looked.saturating_sub(3);
        self.looked = self.bytes.len();
        if self.line.is_none() {
            self.line = find(&self.bytes[from..], b"\r\n").map(|at| from + at);
        }
        let Some(line) = self.line else {
            return if self.bytes.len() > MOST_LINE + 1 { Err(TOO_LARGE) } else { Ok(None) };
        };
        if line > MOST_LINE {
            return Err(TOO_LARGE);
        }
        // A request without any header ends with its line end and an empty line, so the search begins on the line end itself.
        let begin = from.max(line);
        let Some(end) = find(&self.bytes[begin..], b"\r\n\r\n").map(|at| begin + at) else {
            return if self.bytes.len() > line + 2 + MOST_HEADERS + 1 { Err(TOO_LARGE) } else { Ok(None) };
        };
        if end.saturating_sub(line) > MOST_HEADERS {
            return Err(TOO_LARGE);
        }
        judge(&self.bytes[..end], line)?;
        Ok(Some(std::mem::take(self).bytes))
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// A whole head without its last line end. `line`: where the request line ends.
fn judge(head: &[u8], line: usize) -> Result<(), Refused> {
    let (first, rest) = (&head[..line], head.get(line + 2..).unwrap_or_default());
    let first = std::str::from_utf8(first).map_err(|_| MALFORMED)?;
    let mut words = first.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1"), None) = (words.next(), words.next(), words.next(), words.next()) else { return Err(MALFORMED) };
    if !is_token(method) {
        return Err(MALFORMED);
    }
    target::judge(target)?;

    let (mut lengths, mut encodings, mut lines) = (0, 0, 0);
    if !rest.is_empty() {
        for header in split_lines(rest) {
            lines += 1;
            // A lone CR or LF is a line end to some readers and not to others. A line that begins with a space continues the one before.
            if header.iter().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
                return Err(MALFORMED);
            }
            let colon = header.iter().position(|b| *b == b':').ok_or(MALFORMED)?;
            let name = std::str::from_utf8(&header[..colon]).ok().filter(|n| is_token(n)).ok_or(MALFORMED)?;
            let value = header[colon + 1..].trim_ascii();
            if name.eq_ignore_ascii_case("content-length") {
                lengths += 1;
                if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
                    return Err(Refused::bad("the Content-Length is no number"));
                }
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                encodings += 1;
                if !value.eq_ignore_ascii_case(b"chunked") {
                    return Err(Refused::bad("the one Transfer-Encoding is chunked"));
                }
            }
        }
    }
    if lines > MOST_LINES {
        return Err(TOO_LARGE);
    }
    if lengths + encodings > 1 {
        return Err(Refused::bad("the length of the body is given twice"));
    }
    Ok(())
}

/// The lines between `\r\n`.
fn split_lines(mut rest: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut over = false;
    std::iter::from_fn(move || {
        if over {
            return None;
        }
        match find(rest, b"\r\n") {
            Some(at) => {
                let line = &rest[..at];
                rest = &rest[at + 2..];
                Some(line)
            }
            None => {
                over = true;
                Some(rest)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(text: &str) -> Result<Option<Vec<u8>>, Refused> {
        Head::default().take(text.as_bytes())
    }

    fn status(text: &str) -> u16 {
        whole(text).unwrap_err().status.as_u16()
    }

    #[test]
    fn a_head_is_whole_at_its_empty_line_however_it_arrives() {
        let text = "POST /api/x HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc";
        assert_eq!(whole(text).unwrap().unwrap(), text.as_bytes(), "with the bytes after it");
        assert_eq!(whole("GET /ws HTTP/1.1\r\n\r\n").unwrap().unwrap().len(), 20, "no header at all");
        let mut head = Head::default();
        let end = text.len() - 3;
        for (n, byte) in text.as_bytes()[..end].iter().enumerate() {
            let got = head.take(&[*byte]).unwrap();
            assert_eq!(got.is_some(), n + 1 == end, "byte {n}");
        }
        assert!(head.is_empty(), "ready for the next");
    }

    #[test]
    fn what_the_library_would_take_and_the_spec_does_not() {
        for bad in [
            "Content-Length: 3\r\nContent-Length: 3",
            "Content-Length: 3\r\ncontent-length: 4",
            "Content-Length: 3\r\nTransfer-Encoding: chunked",
            "Transfer-Encoding: chunked\r\nTransfer-Encoding: chunked",
            "Transfer-Encoding: gzip, chunked",
            "Transfer-Encoding: identity",
            "Content-Length: +3",
            "Content-Length: 3, 3",
            "Content-Length:",
            "Content-Length : 3",
            "A: b\nContent-Length: 3",
            "A: b\rContent-Length: 3",
            "A: b\r\n Content-Length: 3",
            "no colon",
            ": no name",
            "A: \0",
        ] {
            assert_eq!(status(&format!("POST /api/x HTTP/1.1\r\n{bad}\r\n\r\n")), 400, "{bad:?}");
        }
        for line in ["GET /api/x HTTP/1.0", "GET /api/x HTTP/2", "GET /api/x", "GET  /api/x HTTP/1.1", "GET /api/x y HTTP/1.1", " GET /api/x HTTP/1.1", "G@T /api/x HTTP/1.1", "GET /api/x HTTP/1.1 ", "GET\t/api/x\tHTTP/1.1", "GET /api/x\nA: b HTTP/1.1", "", "GET http://127.0.0.1/api/x HTTP/1.1"] {
            assert_eq!(status(&format!("{line}\r\nHost: x\r\n\r\n")), 400, "{line:?}");
        }
        assert!(whole("PATCH /api/x?q=%0A HTTP/1.1\r\nX: \u{e9}\r\nEmpty:\r\n\r\n").unwrap().is_some());
    }

    #[test]
    fn the_sizes_one_step_under_and_over() {
        let line = |n: usize| format!("GET /api/{} HTTP/1.1", "a".repeat(n - 18));
        assert_eq!(line(MOST_LINE).len(), MOST_LINE);
        assert!(whole(&format!("{}\r\n\r\n", line(MOST_LINE))).unwrap().is_some());
        assert_eq!(status(&format!("{}\r\n\r\n", line(MOST_LINE + 1))), 431);
        assert_eq!(status(&"a".repeat(MOST_LINE + 2)), 431, "no line end in sight");
        let headers = |n: usize| format!("GET /api/x HTTP/1.1\r\nA: {}\r\n\r\n", "a".repeat(n - 5));
        assert!(whole(&headers(MOST_HEADERS)).unwrap().is_some());
        assert_eq!(status(&headers(MOST_HEADERS + 1)), 431);
        assert_eq!(status(&format!("GET /api/x HTTP/1.1\r\nA: {}", "a".repeat(MOST_HEADERS))), 431, "no end in sight");
        assert!(whole(&format!("GET /api/x HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(100))).unwrap().is_some());
        assert_eq!(status(&format!("GET /api/x HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(101))), 431);
    }
}
