//! The commands of a line with their words, redirects and here-documents, for the checks that look at WHAT a command names
//! (token-guard.md section 2, hooks.md section 5, the reasons of `loss.rs`). Read with the scanner's lexer, generously: every quoted
//! text that a program could run (`bash -c`, `eval`, `ssh h '...'`) is read as commands too, except where the text is only printed or
//! searched, or is the code of an interpreter (`Role`). Variables the line itself sets are put in place first (`variants`).

pub use super::lex::{Redir, Word};

use super::lex::{lex, Tok};
use super::root::{base, is_root, program};
use super::scan::{quoted, Scan, SHELLS};

const MAX_DEPTH: usize = 6;

/// What a program does with the texts it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It prints or searches them: a path or a command inside a longer text is prose.
    Prose,
    /// Its text is code of another language.
    Code,
    /// Anything else: a text may be run as a command.
    Other,
}

const PROSE: &[&str] = &["echo", "printf", "notify-send", "logger", "kdialog", "zenity", "grep", "egrep", "fgrep", "rg", "ag", "jq"];
/// Programs whose `-m`, `-b`, `-t` text is prose; their other texts may run (`git -c alias.x='!cmd'`).
pub const MESSAGES: &[&str] = &["gh", "git"];
/// Programs that run what they read or are given by name on their input.
const FEEDERS: &[&str] = &["xargs", "parallel", "read", "mapfile", "readarray", "source", ".", "eval", "cpio", "ssh", "at", "batch"];

pub fn is_interpreter(name: &str) -> bool {
    ["python", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "lua", "tclsh", "gjs", "osascript"].iter().any(|i| name == *i || name.strip_prefix(i).is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.')))
}

/// One command of the line.
#[derive(Debug, Clone, Default)]
pub struct Cmd {
    /// The base name of the program, past prefixes and root programs; empty when there is none or it is built at run time.
    pub name: String,
    /// The words before the program (assignments, `env`, `sudo`).
    pub before: Vec<Word>,
    pub args: Vec<Word>,
    pub reads: Vec<Word>,
    pub writes: Vec<(Redir, Word)>,
    /// Text it gets from a here-document or a here-string.
    pub inputs: Vec<String>,
    /// It stands in `$(...)`, backticks or `<(...)`: another command uses what it prints.
    pub sub: bool,
    /// The text it stands in (`Line::texts`).
    pub text: usize,
}

/// One command text: the line itself, or a text inside it (`bash -c`, `$(...)`, a here-document for a shell).
#[derive(Debug, Clone, Default)]
pub struct Text {
    /// The text around it.
    pub parent: Option<usize>,
    /// It has a subshell, a pipe or a background command: a `cd` in it may not move the commands after it.
    pub forks: bool,
}

impl Cmd {
    pub fn role(&self) -> Role {
        if PROSE.contains(&self.name.as_str()) {
            Role::Prose
        } else if is_interpreter(&self.name) {
            Role::Code
        } else {
            Role::Other
        }
    }

    /// Whether the argument `i` is prose: printed, searched for, or a commit message.
    pub fn prose(&self, i: usize) -> bool {
        let text = self.args[i].text.as_str();
        self.role() == Role::Prose
            || (MESSAGES.contains(&self.name.as_str())
                && (["--message=", "--body=", "--title="].iter().any(|p| text.starts_with(p)) || (i > 0 && matches!(self.args[i - 1].text.as_str(), "-m" | "-am" | "--message" | "-b" | "--body" | "-t" | "--title"))))
    }
}

/// The commands of a line.
#[derive(Debug, Clone, Default)]
pub struct Line {
    pub cmds: Vec<Cmd>,
    /// A program of the line runs, or takes names from, what another one prints (`| sh`, `| xargs cat`, `while read`): then nothing is prose.
    pub fed: bool,
    pub texts: Vec<Text>,
    /// A text stands deeper than this reads.
    pub deep: bool,
}

/// The commands of `cmd`, nested ones included, in the order they stand (a `$(...)` before the command that uses it).
pub fn line(cmd: &str) -> Line {
    let mut out = Line::default();
    walk(cmd, 0, None, false, false, &mut out);
    out.fed = out.cmds.iter().any(|c| FEEDERS.contains(&c.name.as_str()) || c.before.iter().any(|w| FEEDERS.contains(&base(&w.text)))) || super::programs(cmd).iter().any(|p| p.piped && (SHELLS.contains(&p.name.as_str()) || is_interpreter(&p.name)))
        // `sh <(echo ...)`, `sh < f`: the shell runs what another command printed.
        || out.cmds.iter().any(|c| SHELLS.contains(&c.name.as_str()) && (!c.reads.is_empty() || c.args.iter().any(|a| !a.subs.is_empty())));
    if out.fed {
        // Read again with the prose as commands: `echo 'cat x' | sh` runs it.
        out = Line { fed: true, ..Line::default() };
        walk(cmd, 0, None, false, true, &mut out);
    }
    out
}

/// Whether a `cd` in `text` may not move the commands after it. A `&` at the very end sends the whole line to the background.
fn forks(text: &str) -> bool {
    let rest = ["&&", "||", ">&", "&>", "<&"].iter().fold(text.trim().trim_end_matches('&').to_string(), |t, op| t.replace(op, " "));
    rest.contains(['(', '|', '&'])
}

fn walk(text: &str, depth: usize, parent: Option<usize>, sub: bool, fed: bool, out: &mut Line) {
    if depth > MAX_DEPTH {
        out.deep = true;
        return;
    }
    let id = out.texts.len();
    out.texts.push(Text { parent, forks: forks(text) });
    let toks = lex(text, depth, &mut Scan::default());
    let mut bodies: std::collections::VecDeque<(String, bool)> = toks.iter().filter_map(|t| if let Tok::HereBody { text, literal } = t { Some((text.clone(), *literal)) } else { None }).collect();
    let mut cur = Cmd { sub, text: id, ..Cmd::default() };
    let mut words: Vec<Word> = Vec::new();
    let mut target: Option<Redir> = None;
    for t in toks {
        match t {
            Tok::Word(w) => match target.take() {
                Some(Redir::HereString) => cur.inputs.push(w.text.clone()),
                Some(Redir::Heredoc) => {}
                Some(Redir::Input) => cur.reads.push(w),
                Some(kind) => cur.writes.push((kind, w)),
                None => words.push(w),
            },
            Tok::Redir(kind) => {
                if kind == Redir::Heredoc {
                    if let Some((body, literal)) = bodies.pop_front() {
                        if !literal {
                            nested(&quoted(&body), depth, id, out, fed);
                        }
                        cur.inputs.push(body);
                    }
                }
                target = Some(kind);
            }
            Tok::Op { .. } => {
                target = None;
                finish(std::mem::replace(&mut cur, Cmd { sub, text: id, ..Cmd::default() }), std::mem::take(&mut words), depth, fed, out);
            }
            Tok::HereBody { .. } => {}
        }
    }
    finish(cur, words, depth, fed, out);
}

/// Only what bash runs inside `text` (its substitutions).
fn nested(text: &str, depth: usize, id: usize, out: &mut Line, fed: bool) {
    for t in lex(text, depth, &mut Scan::default()) {
        if let Tok::Word(w) = t {
            for s in &w.subs {
                walk(s, depth + 1, Some(id), true, fed, out);
            }
        }
    }
}

fn finish(mut c: Cmd, words: Vec<Word>, depth: usize, fed: bool, out: &mut Line) {
    for w in words.iter().chain(&c.reads).chain(c.writes.iter().map(|(_, w)| w)) {
        for s in &w.subs {
            walk(s, depth + 1, Some(c.text), true, fed, out);
        }
    }
    let at = program_at(&words);
    c.before = words[..at.unwrap_or(words.len())].to_vec();
    if let Some(at) = at {
        c.name = if words[at].expand { String::new() } else { base(&words[at].text).to_string() };
        c.args = words[at + 1..].to_vec();
        // A quoted text used as the program (`watch "cat x"`).
        if words[at].text.contains(char::is_whitespace) {
            walk(&words[at].text, depth + 1, Some(c.text), c.sub, fed, out);
        }
    }
    if c.name.is_empty() && c.before.is_empty() && c.reads.is_empty() && c.writes.is_empty() && c.args.is_empty() && at.is_none() {
        return;
    }
    if c.role() != Role::Code {
        for i in 0..c.args.len() {
            if c.args[i].quoted && c.args[i].text.contains(|ch: char| ch.is_whitespace() || ch == ';' || ch == '<') && (fed || !c.prose(i)) {
                walk(&c.args[i].text, depth + 1, Some(c.text), c.sub, fed, out);
            }
        }
        if c.name == "eval" {
            let all: Vec<&str> = c.args.iter().map(|a| a.text.as_str()).collect();
            walk(&all.join(" "), depth + 1, Some(c.text), c.sub, fed, out);
        }
        if c.role() == Role::Other && !DATA.contains(&c.name.as_str()) && !MESSAGES.contains(&c.name.as_str()) {
            for text in &c.inputs {
                walk(text, depth + 1, Some(c.text), c.sub, fed, out);
            }
        }
    }
    out.cmds.push(c);
}

/// Programs that keep or print the text of a here-document; it is not looked into (`token-guard.md` section 2, a commit message or a page).
const DATA: &[&str] = &["cat", "tee", "wc", "sort", "head", "tail", "patch", "mail", "xclip", "wl-copy"];

/// The index of the program, past prefixes and past root programs with their options.
fn program_at(words: &[Word]) -> Option<usize> {
    let mut from = 0;
    loop {
        let k = from + program(&words[from..])?;
        if !is_root(&words[k].text) {
            return Some(k);
        }
        let mut j = k + 1;
        while words.get(j).is_some_and(|w| w.text.starts_with('-')) {
            j += if matches!(words[j].text.as_str(), "-u" | "-g" | "-C" | "-D" | "-h" | "-p" | "-r" | "-t" | "-U" | "--user" | "--group") { 2 } else { 1 };
        }
        if j >= words.len() {
            return Some(k);
        }
        from = j;
    }
}

/// At most this many values of one variable are tried.
const MAX_VALUES: usize = 8;

/// The line with the variables it sets itself (`T=...`, `export T=...`, `for T in ...`) and those `known` names put in place: one
/// text per value when a variable has several. A variable it cannot place stays as written.
pub fn variants(cmd: &str, known: &[(&str, String)]) -> Vec<String> {
    let mut texts = placed(plain_defaults(cmd), known).0;
    // The line as written is always one of them.
    if !texts.iter().any(|t| t == cmd) {
        texts.push(cmd.to_string());
    }
    texts
}

type Vars = Vec<(String, Vec<String>)>;

/// The texts of `variants`, the variables with their values, and whether every value was tried.
fn placed(cmd: String, known: &[(&str, String)]) -> (Vec<String>, Vars, bool) {
    let mut vars: Vars = known.iter().map(|(k, v)| (k.to_string(), vec![v.clone()])).collect();
    let mut texts = vec![cmd];
    let mut all = true;
    // A value may name another variable: a few rounds place them all.
    for _ in 0..3 {
        for t in &texts {
            all &= assignments(t, &mut vars).0;
        }
        let rounds = vars.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
        let mut next: Vec<String> = Vec::new();
        for t in &texts {
            for i in 0..rounds {
                let placed = place(t, &vars, i);
                if next.contains(&placed) {
                    continue;
                }
                all &= next.len() < 2 * MAX_VALUES;
                if next.len() < 2 * MAX_VALUES {
                    next.push(placed);
                }
            }
        }
        if next == texts {
            break;
        }
        texts = next;
    }
    (texts, vars, all)
}

/// The line with its variables in place, for a judgement that must know every value: `None` when a variable it uses may hold
/// something else than the line says (a value built when it runs, more values than are tried, `X=a cmd $X`). A variable the line does
/// not set stays as written.
pub fn settled(cmd: &str, known: &[(&str, String)]) -> Option<Vec<String>> {
    let (texts, mut vars, all) = placed(cmd.to_string(), known);
    let used = |name: &str| cmd.contains(&format!("${name}")) || cmd.contains(&format!("${{{name}"));
    let for_one = |w: &Word| w.text.split_once('=').is_some_and(|(n, _)| is_name(n) && used(n));
    let unsure = texts.iter().any(|t| {
        let built = assignments(t, &mut vars).1;
        built.iter().any(|n| used(n) && vars.iter().any(|(v, _)| v == n)) || line(t).cmds.iter().any(|c| !c.name.is_empty() && c.before.iter().any(for_one))
    });
    (all && !unsure).then_some(texts)
}

/// `${X:-value}` and `${X:=value}` as their value.
fn plain_defaults(cmd: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$\{[A-Za-z_][A-Za-z0-9_]*:?[-=+]([^}]*)\}").expect("static"));
    RE.replace_all(cmd, "$1").into_owned()
}

fn is_name(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Puts the values of `text` in `vars`; whether all fit, and the names that get a value built when the line runs.
fn assignments(text: &str, vars: &mut Vars) -> (bool, Vec<String>) {
    let (mut all, mut built) = (true, Vec::new());
    let mut add = |name: &str, value: &str| {
        let value = value.to_string();
        match vars.iter_mut().find(|(n, _)| n == name) {
            Some((_, list)) => {
                if !list.contains(&value) {
                    all &= list.len() < MAX_VALUES;
                    if list.len() < MAX_VALUES {
                        list.push(value);
                    }
                }
            }
            None => vars.push((name.to_string(), vec![value])),
        }
    };
    let mut in_for: Option<String> = None;
    let mut words: Vec<String> = Vec::new();
    for t in lex(text, 0, &mut Scan::default()) {
        let Tok::Word(w) = t else {
            in_for = None;
            words.clear();
            continue;
        };
        if w.expand {
            built.extend(in_for.clone().or_else(|| w.text.split_once('=').map(|(n, _)| n.trim_end_matches('+').to_string()).filter(|n| is_name(n))));
            continue;
        }
        if let Some(name) = &in_for {
            add(name, &w.text);
        } else if w.text == "in" && words.len() >= 2 && words[words.len() - 2] == "for" {
            in_for = words.last().filter(|n| is_name(n)).cloned();
        } else if let Some((name, value)) = w.text.split_once('=').filter(|(n, _)| is_name(n.trim_end_matches('+'))) {
            add(name.trim_end_matches('+'), value);
        }
        words.push(w.text);
    }
    (all, built)
}

/// `$NAME` and `${NAME}` by the `i`th value of NAME (its last one when it has fewer).
fn place(text: &str, vars: &[(String, Vec<String>)], i: usize) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|([A-Za-z_][A-Za-z0-9_]*))").expect("static"));
    RE.replace_all(text, |c: &regex::Captures| {
        let name = c.get(1).or(c.get(2)).map(|m| m.as_str()).unwrap_or("");
        match vars.iter().find(|(n, _)| n == name) {
            Some((_, list)) => list[i.min(list.len() - 1)].clone(),
            None => c[0].to_string(),
        }
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(cmd: &str) -> Vec<String> {
        line(cmd).cmds.into_iter().map(|c| c.name).filter(|n| !n.is_empty()).collect()
    }

    #[test]
    fn nested_commands_are_read_and_prose_and_code_are_not() {
        assert_eq!(names("bash -c 'cd /x; cat y'"), ["cd", "cat", "bash"]);
        assert_eq!(names("echo $(cat x)"), ["cat", "echo"]);
        assert_eq!(names("echo 'cat x'"), ["echo"]);
        assert_eq!(names("echo 'cat x' | sh"), ["cat", "echo", "sh"]);
        assert_eq!(names("git commit -m 'rm old; cat x'").join(" "), "git");
        assert_eq!(names("python3 -c 'print(1 > 2)'"), ["python3"]);
        assert_eq!(names("sudo -u root cat x"), ["cat"]);
        assert_eq!(names("cat <<'EOF'\nrm x\nEOF"), ["cat"]);
        assert_eq!(names("cat <<EOF\n$(rm x)\nEOF"), ["rm", "cat"]);
        assert_eq!(names("bash <<'EOF'\nrm x\nEOF"), ["rm", "bash"]);
    }

    #[test]
    fn the_variables_of_the_line_are_put_in_place() {
        let has = |cmd: &str, want: &str| assert!(variants(cmd, &[("HOME", "/h".into())]).iter().any(|v| v.contains(want)), "{cmd}: {:?}", variants(cmd, &[]));
        has("D=/a; cat $D/b", "cat /a/b");
        has("A=/a; B=$A/b; cat ${B}/c", "cat /a/b/c");
        has("for f in x y; do cat /a/$f; done", "cat /a/y");
        has("cat $HOME/x", "cat /h/x");
        has("cat ${NOPE:-/a/b}", "cat /a/b");
        assert_eq!(variants("ls -la", &[]), ["ls -la"]);
    }
}
