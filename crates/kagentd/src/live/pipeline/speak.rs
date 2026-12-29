//! The Brain's text as speakable pieces (voice.md section 15.2): sentence by sentence as the text arrives, so the first sentence is spoken
//! while the rest is still being written. Pure; tested.

use kagent_core::util::speakable;

/// A piece is at least this long (shorter ones join the next).
pub const MIN_PIECE: usize = 12;
/// A piece is at most this long, characters (cut at a space).
pub const MAX_PIECE: usize = 400;
/// At most this many characters are spoken of one answer; then the note is said once and the rest is dropped.
pub const MAX_SPOKEN: usize = 1200;
pub const MORE: &str = "More is on screen.";

#[derive(Default)]
pub struct Chunker {
    buf: String,
    spoken: usize,
    capped: bool,
}

/// Where the first piece of `buf` ends (a byte offset), outside a code block: at a sentence end, a line end, or at `MAX_PIECE` characters.
/// `None` when no piece is complete yet. A fence that is still open holds everything after it back.
fn cut_point(buf: &str) -> Option<usize> {
    let mut in_fence = false;
    let mut line_start = 0;
    let mut chars = 0;
    let bytes: Vec<(usize, char)> = buf.char_indices().collect();
    let mut i = 0;
    while i < bytes.len() {
        let (at, c) = bytes[i];
        if at == line_start {
            let line = buf[at..].lines().next().unwrap_or("").trim_start();
            if line.starts_with("```") || line.starts_with("~~~") {
                in_fence = !in_fence;
            }
        }
        chars += 1;
        if c == '\n' {
            line_start = at + 1;
            // A block of code ends where its closing fence line does.
            if !in_fence && buf[..at].trim().chars().count() >= MIN_PIECE {
                return Some(at + 1);
            }
        } else if !in_fence && matches!(c, '.' | '!' | '?') {
            // A sentence end needs the whitespace after it: "3.5" and "e.g.x" are not ends, and the last character of the buffer may be
            // the start of more.
            if let Some((_, next)) = bytes.get(i + 1) {
                if next.is_whitespace() && buf[..=at].trim().chars().count() >= MIN_PIECE {
                    return Some(at + c.len_utf8());
                }
            }
        }
        if !in_fence && chars >= MAX_PIECE {
            // No end in sight: cut at the last space before here.
            if let Some(b) = buf[..at].rfind(char::is_whitespace) {
                return Some(b + 1);
            }
        }
        i += 1;
    }
    None
}

impl Chunker {
    /// The text that came in; the pieces that are complete now.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(end) = cut_point(&self.buf) {
            let chunk: String = self.buf.drain(..end).collect();
            out.extend(self.piece(&chunk));
        }
        out
    }

    /// The answer is complete: whatever is left, as a last piece.
    pub fn finish(&mut self) -> Vec<String> {
        let rest = std::mem::take(&mut self.buf);
        self.piece(&rest).into_iter().collect()
    }

    /// Start a new answer.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn spoken(&self) -> usize {
        self.spoken
    }

    fn piece(&mut self, chunk: &str) -> Vec<String> {
        if self.capped {
            return Vec::new();
        }
        let text = speakable(chunk, MAX_PIECE);
        if text.is_empty() {
            return Vec::new();
        }
        if self.spoken + text.chars().count() > MAX_SPOKEN {
            self.capped = true;
            return vec![MORE.to_string()];
        }
        self.spoken += text.chars().count();
        vec![text]
    }
}

/// A whole text said at once, not written by the Brain (the greeting and the morning report): its pieces, each cleaned by
/// `util::speakable` (no list dashes, no code), with no cap on the total: the report is read to its end.
pub fn pieces(text: &str) -> Vec<String> {
    let mut buf = format!("{text}\n");
    let mut out = Vec::new();
    while let Some(end) = cut_point(&buf) {
        let chunk: String = buf.drain(..end).collect();
        out.push(speakable(&chunk, MAX_PIECE));
    }
    out.push(speakable(&buf, MAX_PIECE));
    out.retain(|p| !p.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(deltas: &[&str]) -> Vec<String> {
        let mut c = Chunker::default();
        let mut out: Vec<String> = deltas.iter().flat_map(|d| c.push(d)).collect();
        out.extend(c.finish());
        out
    }

    #[test]
    fn the_first_sentence_is_a_piece_before_the_answer_is_complete() {
        let mut c = Chunker::default();
        assert!(c.push("The CPU is at 45 degrees").is_empty(), "no end yet");
        assert!(c.push(" and the fans are quiet.").is_empty(), "the end of the buffer may be the start of more");
        assert_eq!(c.push(" Memory is fine"), vec!["The CPU is at 45 degrees and the fans are quiet."]);
        assert_eq!(c.finish(), vec!["Memory is fine"]);
    }

    #[test]
    fn short_sentences_join_the_next_and_decimals_do_not_end_one() {
        assert_eq!(all(&["Yes. It is 3.5 GHz today. Anything else?"]), vec!["Yes. It is 3.5 GHz today.", "Anything else?"]);
    }

    #[test]
    fn markdown_is_spoken_as_text_and_code_as_a_note() {
        let out = all(&["Here is the fix:\n\n", "```sh\nsystemctl restart foo\n```\n", "Then **check** the [log](http://x).\n"]);
        assert_eq!(out, vec!["Here is the fix:", "The code is on screen.", "Then check the log."]);
        // A fence still open when the answer ends is one note, never read out.
        assert_eq!(all(&["Run this.\n```sh\nrm -rf"]), vec!["Run this. The code is on screen."], "a short sentence joins the note");
    }

    #[test]
    fn a_long_run_without_an_end_is_cut_at_a_space() {
        let words = "word ".repeat(120);
        let out = all(&[&words]);
        assert!(out.len() >= 2 && out.iter().all(|p| p.chars().count() <= MAX_PIECE), "{:?}", out.iter().map(|p| p.len()).collect::<Vec<_>>());
        assert_eq!(out.join(" ").split_whitespace().count(), 120, "no word is lost");
    }

    #[test]
    fn at_most_1200_characters_are_spoken_then_the_note_once() {
        let sentence = "This is one sentence of about fifty characters. ";
        let out = all(&[&sentence.repeat(40)]);
        let total: usize = out.iter().filter(|p| *p != MORE).map(|p| p.chars().count()).sum();
        assert!(total <= MAX_SPOKEN && total > MAX_SPOKEN - 200, "{total}");
        assert_eq!(out.last().map(String::as_str), Some(MORE));
        assert_eq!(out.iter().filter(|p| *p == MORE).count(), 1);
    }

    /// The morning report in pipeline voice (calendar.md section 6): the runs it names are read as sentences, the dashes of its list are
    /// not, and a long report is read to its end.
    #[test]
    fn the_morning_report_is_read_whole_and_without_its_list_marks() {
        let report = "Good morning, Ana. Today, Wednesday 16 December:\n- 10:00 Standup\n\nWork, since the last report:\n- Run \"Build it\" finished: 2 of 2 tasks done.\n- Run \"Parser\" failed: 1 of 3 tasks done. Reason on the Runs page.";
        let out = pieces(report);
        assert!(out.iter().all(|p| !p.trim_start().starts_with('-')), "{out:?}");
        let all = out.join(" ");
        assert!(all.contains("Build it") && all.contains("finished: 2 of 2 tasks done") && all.contains("failed: 1 of 3 tasks done. Reason on the Runs page."), "{all}");
        let long = "This is one sentence of about fifty characters. ".repeat(40);
        let out = pieces(&long);
        assert!(out.iter().map(|p| p.chars().count()).sum::<usize>() > MAX_SPOKEN && !out.iter().any(|p| p == MORE), "read to its end");
        assert!(pieces("").is_empty() && pieces("  \n").is_empty());
    }

    #[test]
    fn nothing_to_say_is_no_piece() {
        assert!(all(&["", "  \n"]).is_empty());
        assert!(all(&["::widget{title=\"x\"}\n"]).is_empty(), "a directive line is not spoken");
        assert!(all(&["::diagram{id=\"s/1\"}\n"]).is_empty(), "nor a diagram line");
    }
}
