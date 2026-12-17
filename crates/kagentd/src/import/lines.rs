//! A line reader that never holds a line over its cap: a line over it is skipped to its end, whole, and reported.

use std::io::{self, BufRead};

pub enum Line {
    Text(Vec<u8>),
    /// The line was longer than the cap; it has been read past.
    TooLong,
    Eof,
}

pub fn read_line<R: BufRead>(reader: &mut R, max: usize) -> io::Result<Line> {
    let mut line: Vec<u8> = Vec::new();
    let mut over = false;
    let mut any = false;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(if !any { Line::Eof } else if over { Line::TooLong } else { Line::Text(line) });
        }
        any = true;
        let (end, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(i) => (i, true),
            None => (chunk.len(), false),
        };
        if !over {
            if line.len() + end > max {
                over = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(&chunk[..end]);
            }
        }
        reader.consume(end + usize::from(done));
        if done {
            if !over && line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(if over { Line::TooLong } else { Line::Text(line) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn all(data: &[u8], cap: usize, buf: usize) -> Vec<String> {
        let mut r = BufReader::with_capacity(buf, data);
        let mut out = Vec::new();
        loop {
            match read_line(&mut r, cap).unwrap() {
                Line::Text(t) => out.push(String::from_utf8_lossy(&t).into_owned()),
                Line::TooLong => out.push("<too long>".into()),
                Line::Eof => return out,
            }
        }
    }

    #[test]
    fn a_long_line_is_skipped_whole_and_the_next_one_is_read() {
        assert_eq!(all(b"ab\n0123456789012345678901\ncd\r\nlast", 10, 4), ["ab", "<too long>", "cd", "last"]);
        assert_eq!(all(b"0123456789", 10, 3), ["0123456789"], "no newline at the end: the cap is inclusive");
        assert_eq!(all(b"01234567890", 10, 3), ["<too long>"]);
        assert_eq!(all(b"", 10, 3), Vec::<String>::new());
        assert_eq!(all(b"\n\n", 10, 3), ["", ""]);
    }
}
