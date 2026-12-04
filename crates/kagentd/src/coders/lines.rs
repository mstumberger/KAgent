//! Lines of a tool's stdout with a limit (coders.md section 1.3): a line longer than `MAX_LINE` bytes is read to its end and dropped
//! whole (`Line::TooLong`), so a tool that prints a megabyte without a newline cannot grow the daemon's memory. Cancel safe: the
//! state is in the struct, the only await is `fill_buf`.

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// The longest line that is read (1 MiB).
pub const MAX_LINE: usize = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Text(String),
    TooLong,
}

pub struct BoundedLines<R> {
    reader: R,
    buf: Vec<u8>,
    skipping: bool,
    limit: usize,
}

impl<R: AsyncBufRead + Unpin> BoundedLines<R> {
    pub fn new(reader: R) -> Self {
        Self::with_limit(reader, MAX_LINE)
    }

    pub fn with_limit(reader: R, limit: usize) -> Self {
        Self { reader, buf: Vec::new(), skipping: false, limit }
    }

    fn finish(&mut self) -> Line {
        let skipped = std::mem::take(&mut self.skipping);
        let bytes = std::mem::take(&mut self.buf);
        if skipped {
            return Line::TooLong;
        }
        Line::Text(String::from_utf8_lossy(&bytes).trim_end_matches('\r').to_string())
    }

    /// The next line; the last one needs no newline (a stream cut mid-line gives its start). `None` at the end of the stream.
    pub async fn next(&mut self) -> std::io::Result<Option<Line>> {
        loop {
            let chunk = self.reader.fill_buf().await?;
            if chunk.is_empty() {
                return Ok((self.skipping || !self.buf.is_empty()).then(|| self.finish()));
            }
            let (end, used) = match chunk.iter().position(|b| *b == b'\n') {
                Some(i) => (Some(i), i + 1),
                None => (None, chunk.len()),
            };
            let piece = &chunk[..end.unwrap_or(chunk.len())];
            if !self.skipping {
                if self.buf.len() + piece.len() > self.limit {
                    self.skipping = true;
                    self.buf.clear();
                } else {
                    self.buf.extend_from_slice(piece);
                }
            }
            self.reader.consume(used);
            if end.is_some() {
                return Ok(Some(self.finish()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn all(input: &[u8], limit: usize) -> Vec<Line> {
        let mut lines = BoundedLines::with_limit(tokio::io::BufReader::with_capacity(8, input), limit);
        let mut out = Vec::new();
        while let Some(l) = lines.next().await.unwrap() {
            out.push(l);
        }
        out
    }

    fn text(s: &str) -> Line {
        Line::Text(s.into())
    }

    #[tokio::test]
    async fn lines_are_read_whole_across_small_chunks_and_the_last_needs_no_newline() {
        assert_eq!(all(b"one\ntwo\r\nthree", 100).await, [text("one"), text("two"), text("three")]);
        assert_eq!(all(b"", 100).await, []);
        assert_eq!(all(b"\n\nx\n", 100).await, [text(""), text(""), text("x")]);
    }

    #[tokio::test]
    async fn a_line_over_the_limit_is_dropped_whole_and_the_next_is_read() {
        let mut input = b"ok\n".to_vec();
        input.extend(vec![b'x'; 5000]);
        input.extend(b"\nafter\n");
        assert_eq!(all(&input, 100).await, [text("ok"), Line::TooLong, text("after")]);
        // One that ends the stream.
        assert_eq!(all(&vec![b'y'; 5000], 100).await, [Line::TooLong]);
        // Exactly the limit is kept.
        assert_eq!(all(&[vec![b'z'; 100], b"\n".to_vec()].concat(), 100).await, [text(&"z".repeat(100))]);
    }
}
