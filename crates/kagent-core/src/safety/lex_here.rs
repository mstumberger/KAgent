//! The here-documents of the lexer (`lex.rs`): their bodies are read after the line that opened them.

use super::lex::{Lexer, Tok};

impl Lexer<'_> {
    /// The bodies of the here-documents of the line that just ended: not commands, so
    /// they are checked as plain text (fail closed, `scan::body`), and kept as a token for
    /// what a shell fed with it runs.
    pub(super) fn heredoc_bodies(&mut self) {
        for (delim, strip, quoted) in std::mem::take(&mut self.pending) {
            let mut body = String::new();
            let mut found = false;
            while self.i < self.c.len() {
                let end = self.c[self.i..].iter().position(|&c| c == '\n').map_or(self.c.len(), |n| self.i + n);
                let line: String = self.c[self.i..end].iter().collect();
                self.i = (end + 1).min(self.c.len());
                let shown = if strip { line.trim_start_matches('\t') } else { line.as_str() };
                if shown == delim {
                    found = true;
                    break;
                }
                body.push_str(&line);
                body.push('\n');
            }
            if !found {
                self.out.odd = true;
            }
            let b = super::scan::body(&body);
            self.out.merge(b);
            // For `safety::programs`: a shell that reads it runs it (security review 2 of #309).
            let literal = quoted || !body.contains(['$', '`']);
            self.toks.push(Tok::HereBody { text: body, literal });
        }
    }
}
