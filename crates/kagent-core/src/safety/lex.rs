//! The lexer of the shell scanner (tools.md section 5): bash command text as words,
//! operators and redirects. Quotes, `\` escapes, comments and here-documents are read
//! like bash reads them; the text of `$(...)`, backticks and `<(...)` is scanned as
//! commands of its own (`scan::scan_at`). What it cannot read surely sets `odd`.

use super::scan::{scan_at, Scan};

/// One word after quote removal.
#[derive(Debug, Clone, Default)]
pub struct Word {
    pub text: String,
    /// It has a variable, `$(...)`, a backtick or a process substitution in it.
    pub expand: bool,
    /// Some part of it was quoted or escaped.
    pub quoted: bool,
    /// The command texts of its `$(...)` and backticks, as written.
    pub subs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redir {
    /// `>`, `>>`, `>|`, `<>`, `&>`, `&>>`: the next word is a file that is written.
    Output,
    /// `>&`: the next word is an fd (`2`, `-`) or else a file that is written.
    DupOrOutput,
    /// `<`, `<&`, `<<<`: the next word is only read.
    Input,
    /// `<<`, `<<-`: the next word is a here-document's delimiter.
    Heredoc,
}

#[derive(Debug, Clone)]
pub enum Tok {
    Word(Word),
    /// `;`, newline, `&`, `&&`, `||`, `|`, `(`, `)`: a new command starts after it. `pipe`: it is `|` or `|&` (the next command
    /// reads what this one writes).
    Op { pipe: bool },
    Redir(Redir),
}

struct Lexer<'a> {
    c: Vec<char>,
    i: usize,
    depth: usize,
    out: &'a mut Scan,
    toks: Vec<Tok>,
    cur: Option<Word>,
    /// Here-documents whose body starts after the next newline: (delimiter, strip tabs).
    pending: Vec<(String, bool)>,
    want_delim: Option<bool>,
}

pub fn lex(src: &str, depth: usize, out: &mut Scan) -> Vec<Tok> {
    let mut l = Lexer { c: src.chars().collect(), i: 0, depth, out, toks: Vec::new(), cur: None, pending: Vec::new(), want_delim: None };
    l.run();
    l.flush();
    if l.want_delim.is_some() || !l.pending.is_empty() {
        l.out.odd = true;
    }
    l.toks
}

impl Lexer<'_> {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }

    fn word(&mut self) -> &mut Word {
        self.cur.get_or_insert_with(Word::default)
    }

    fn flush(&mut self) {
        if let Some(w) = self.cur.take() {
            if let Some(strip) = self.want_delim.take() {
                self.pending.push((w.text.clone(), strip));
            }
            self.toks.push(Tok::Word(w));
        }
    }

    fn op(&mut self, len: usize) {
        self.flush();
        let pipe = self.at(0) == Some('|') && self.at(1) != Some('|');
        self.toks.push(Tok::Op { pipe });
        self.i += len;
    }

    fn nested(&mut self, text: &str) {
        let inner = scan_at(text, self.depth + 1);
        self.out.merge(inner);
    }

    fn run(&mut self) {
        while let Some(ch) = self.at(0) {
            match ch {
                ' ' | '\t' | '\r' => {
                    self.flush();
                    self.i += 1;
                }
                '\n' => {
                    self.op(1);
                    self.heredoc_bodies();
                }
                '#' if self.cur.is_none() => {
                    while self.at(0).is_some_and(|c| c != '\n') {
                        self.i += 1;
                    }
                }
                '\\' => {
                    match self.at(1) {
                        Some('\n') => {}
                        Some(next) => {
                            let w = self.word();
                            w.text.push(next);
                            w.quoted = true;
                        }
                        None => {}
                    }
                    self.i += 2;
                }
                '\'' => self.single_quoted(),
                '"' => self.double_quoted(),
                '$' => self.dollar(),
                '`' => self.backtick(),
                ';' => self.op(if self.at(1) == Some(';') { 2 } else { 1 }),
                '&' if self.at(1) == Some('>') => {
                    self.flush();
                    self.i += if self.at(2) == Some('>') { 3 } else { 2 };
                    self.toks.push(Tok::Redir(Redir::Output));
                }
                '&' => self.op(if self.at(1) == Some('&') { 2 } else { 1 }),
                '|' => self.op(if matches!(self.at(1), Some('|') | Some('&')) { 2 } else { 1 }),
                '(' | ')' => self.op(1),
                '<' | '>' if self.at(1) == Some('(') => self.process_substitution(ch),
                '<' | '>' => self.redirect(ch),
                _ => {
                    self.word().text.push(ch);
                    self.i += 1;
                }
            }
        }
    }

    fn single_quoted(&mut self) {
        let start = self.i + 1;
        match self.c[start..].iter().position(|&c| c == '\'') {
            Some(n) => {
                let text: String = self.c[start..start + n].iter().collect();
                let w = self.word();
                w.text.push_str(&text);
                w.quoted = true;
                self.i = start + n + 1;
            }
            None => {
                self.out.odd = true;
                self.i = self.c.len();
            }
        }
    }

    fn double_quoted(&mut self) {
        self.i += 1;
        self.word().quoted = true;
        while let Some(ch) = self.at(0) {
            match ch {
                '"' => {
                    self.i += 1;
                    return;
                }
                '\\' if matches!(self.at(1), Some('"') | Some('\\') | Some('$') | Some('`') | Some('\n')) => {
                    let next = self.at(1).unwrap_or(' ');
                    if next != '\n' {
                        self.word().text.push(next);
                    }
                    self.i += 2;
                }
                '$' => self.dollar(),
                '`' => self.backtick(),
                _ => {
                    self.word().text.push(ch);
                    self.i += 1;
                }
            }
        }
        self.out.odd = true;
    }

    /// `$(...)`, `$((...))`, `${...}`, `$name`, `$'...'`, or a plain `$`.
    fn dollar(&mut self) {
        match self.at(1) {
            Some('(') => {
                let start = self.i + 2;
                let mut sub = None;
                match close_paren(&self.c, start) {
                    Some(end) => {
                        let inner: String = self.c[start..end].iter().collect();
                        self.nested(&inner);
                        sub = Some(inner);
                        self.i = end + 1;
                    }
                    None => {
                        self.out.odd = true;
                        self.i = self.c.len();
                    }
                }
                let w = self.word();
                w.text.push_str("$(...)");
                w.expand = true;
                w.subs.extend(sub);
            }
            Some('{') => {
                let end = self.c[self.i..].iter().position(|&c| c == '}').map(|n| self.i + n);
                match end {
                    Some(end) => self.i = end + 1,
                    None => {
                        self.out.odd = true;
                        self.i = self.c.len();
                    }
                }
                let w = self.word();
                w.text.push_str("${...}");
                w.expand = true;
            }
            Some('\'') => {
                self.i += 1;
                self.single_quoted();
            }
            Some(c) if c.is_ascii_alphanumeric() || "_?@*#$!-".contains(c) => {
                self.i += 2;
                if c.is_ascii_alphabetic() || c == '_' {
                    while self.at(0).is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                        self.i += 1;
                    }
                }
                let w = self.word();
                w.text.push('$');
                w.expand = true;
            }
            _ => {
                self.word().text.push('$');
                self.i += 1;
            }
        }
    }

    fn backtick(&mut self) {
        let start = self.i + 1;
        let mut j = start;
        while j < self.c.len() && self.c[j] != '`' {
            j += if self.c[j] == '\\' { 2 } else { 1 };
        }
        let mut sub = None;
        if j >= self.c.len() {
            self.out.odd = true;
            self.i = self.c.len();
        } else {
            let inner: String = self.c[start..j].iter().collect();
            self.nested(&inner);
            sub = Some(inner);
            self.i = j + 1;
        }
        let w = self.word();
        w.text.push_str("`...`");
        w.expand = true;
        w.subs.extend(sub);
    }

    /// `<(...)` is read; `>(...)` writes to a command: odd (fail closed).
    fn process_substitution(&mut self, ch: char) {
        if ch == '>' {
            self.out.odd = true;
        }
        let start = self.i + 2;
        let mut body = None;
        match close_paren(&self.c, start) {
            Some(end) => {
                let inner: String = self.c[start..end].iter().collect();
                self.nested(&inner);
                self.i = end + 1;
                body = Some(inner);
            }
            None => {
                self.out.odd = true;
                self.i = self.c.len();
            }
        }
        let w = self.word();
        w.text.push_str("<(...)");
        w.expand = true;
        // What it runs is a command of the line too (`safety::programs`).
        w.subs.extend(body);
    }

    fn redirect(&mut self, ch: char) {
        // An fd number is a redirect's only when it is the whole word before it (`2>`), and so is a named fd (`{fd}>`, bash's
        // variable form): it is never the program of the command (security review 1 of #309).
        if self.cur.as_ref().is_some_and(|w| !w.quoted && !w.expand && (fd_number(&w.text) || fd_name(&w.text))) {
            self.cur = None;
        } else {
            self.flush();
        }
        let kind = if ch == '>' {
            match self.at(1) {
                Some('>') | Some('|') => {
                    self.i += 2;
                    Redir::Output
                }
                Some('&') => {
                    self.i += 2;
                    Redir::DupOrOutput
                }
                _ => {
                    self.i += 1;
                    Redir::Output
                }
            }
        } else {
            match (self.at(1), self.at(2)) {
                (Some('<'), Some('<')) => {
                    self.out.odd = true;
                    self.i += 3;
                    Redir::Input
                }
                (Some('<'), next) => {
                    self.i += if next == Some('-') { 3 } else { 2 };
                    self.want_delim = Some(next == Some('-'));
                    Redir::Heredoc
                }
                (Some('>'), _) => {
                    self.i += 2;
                    Redir::Output
                }
                (Some('&'), _) => {
                    self.i += 2;
                    Redir::Input
                }
                _ => {
                    self.i += 1;
                    Redir::Input
                }
            }
        };
        self.toks.push(Tok::Redir(kind));
    }

    /// The bodies of the here-documents of the line that just ended: not commands, so
    /// they are checked as plain text (fail closed, `scan::body`).
    fn heredoc_bodies(&mut self) {
        for (delim, strip) in std::mem::take(&mut self.pending) {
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
        }
    }
}

/// The index of the `)` that closes the `(` before `start`, past quotes and escapes.
fn close_paren(c: &[char], start: usize) -> Option<usize> {
    let (mut depth, mut i) = (1usize, start);
    while i < c.len() {
        match c[i] {
            '\\' => i += 1,
            '\'' => i += c[i + 1..].iter().position(|&x| x == '\'')? + 1,
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                if i >= c.len() {
                    return None;
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `2` in `2>`.
fn fd_number(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// `{fd}` in `{fd}>`: a variable name in braces.
fn fd_name(t: &str) -> bool {
    let Some(name) = t.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else { return false };
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

