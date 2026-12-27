//! The programs a command line runs (tools.md section 5), for what is said of it out loud (voice.md section 12, the review of
//! 2026-12-17): every program of its pipes and chains, of the `-c` bodies of shells and of `$(...)` run as a program, past keywords,
//! assignments and prefixes, each with whether it runs as root and its arguments. Reads with the scanner's lexer; it says what it
//! reads, it decides nothing (the assessment is `scan`).

use super::lex::{lex, Redir, Tok, Word};
use super::root::{base, is_prefix, is_root, program};
use super::scan::{Scan, SHELLS};

/// Nested bodies deeper than this are not read.
const MAX_DEPTH: usize = 8;

/// One program a command line runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Its base name; empty for a program the line builds at run time (`$(...)`, a variable).
    pub name: String,
    /// The program's word as written (`.venv/bin/pip`, `/usr/bin/apt`).
    pub written: String,
    /// It runs as root (`sudo`, `doas`, `pkexec`, `run0`, `su` before it, or inside such a body).
    pub root: bool,
    /// The words after it.
    pub args: Vec<String>,
    /// It reads what the command before it in a pipe wrote.
    pub piped: bool,
    /// The prefixes that run it, by base name (`timeout` in `timeout 5 x`, `nice` and `env` in `env A=1 nice x`).
    pub prefixes: Vec<String>,
    /// It is a shell that runs text from its input that cannot be read first (`curl x | sh`, a here-document with `$` in it).
    pub unread_input: bool,
}

/// The programs of `cmd`, in the order they stand.
pub fn programs(cmd: &str) -> Vec<Program> {
    let mut out = Vec::new();
    walk(cmd, 0, false, &mut out);
    out
}

fn walk(cmd: &str, depth: usize, root: bool, out: &mut Vec<Program>) {
    if depth > MAX_DEPTH {
        return;
    }
    let mut scan = Scan::default();
    let toks = lex(cmd, depth, &mut scan);
    // Here-document bodies come after their line, in the order of the `<<`s.
    let mut bodies: std::collections::VecDeque<Input> =
        toks.iter().filter_map(|t| if let Tok::HereBody { text, literal } = t { Some(Input::Text(text.clone(), *literal)) } else { None }).collect();
    let mut words: Vec<Word> = Vec::new();
    let mut piped = false;
    let mut target: Option<Redir> = None;
    // What the command reads: a here-document or a here-string; else, in a pipe, what the command before it wrote.
    let mut input: Option<Input> = None;
    let mut before: Option<Input> = None;
    for t in toks {
        match t {
            // The word after a redirect is its target (`2>&1`, `> f`, a here-document's delimiter), not an argument.
            Tok::Word(w) => match target.take().inspect(|_| w.subs.iter().for_each(|s| walk(s, depth + 1, false, out))) {
                Some(Redir::HereString) => input = Some(Input::Text(w.text.clone(), !w.expand && !w.ansi)),
                Some(_) => {}
                None => words.push(w),
            },
            Tok::Op { pipe } => {
                // A redirect with no target before an operator (odd text) never hides the next command's program.
                target = None;
                let fed = input.take().or_else(|| if piped { before.take().or(Some(Input::Unread)) } else { None });
                let ws = std::mem::take(&mut words);
                before = pipe.then(|| super::stdin::printed(&ws).map_or(Input::Unread, |t| Input::Text(t, true)));
                simple(&ws, depth, root, piped, fed, out);
                piped = pipe;
            }
            Tok::Redir(kind) => {
                if kind == Redir::Heredoc {
                    input = bodies.pop_front();
                }
                // `sh < file`, `bash 0<f`, `bash < <(curl x)`: a file or another program's output, not readable first (security review 3).
                if kind == Redir::Input {
                    input = Some(Input::Unread);
                }
                target = Some(kind);
            }
            // What an unquoted here-document expands runs, whatever program reads it (`cat <<EOF` with `$(rm x)` in it).
            Tok::HereBody { literal: true, .. } => {}
            Tok::HereBody { text, .. } => {
                for t in lex(&super::scan::quoted(&text), depth, &mut Scan::default()) {
                    if let Tok::Word(w) = t {
                        w.subs.iter().for_each(|s| walk(s, depth + 1, false, out));
                    }
                }
            }
        }
    }
    let fed = input.take().or_else(|| if piped { before.take().or(Some(Input::Unread)) } else { None });
    simple(&words, depth, root, piped, fed, out);
}

/// The text a command reads on its input, when the line says it.
#[derive(Debug, Clone)]
enum Input {
    /// A here-document, a here-string or what a literal `echo`/`printf` before it in the pipe printed; `true`: nothing in it is
    /// expanded, so it is the text the command reads.
    Text(String, bool),
    /// What another program wrote: not known before it runs.
    Unread,
}

/// Options of the root programs that take a value (`sudo -u user`).
const ROOT_VALUES: &[&str] = &["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U", "--user", "--group"];

fn simple(words: &[Word], depth: usize, mut root: bool, piped: bool, input: Option<Input>, out: &mut Vec<Program>) {
    if depth > MAX_DEPTH {
        return;
    }
    // What `$(...)`, backticks and `<(...)` run, in any word (an argument too: `echo $(flatpak install x)`), runs before the command
    // (security review 1 of #309). They run as the owner: the shell expands them before `sudo` starts.
    for w in words {
        for inner in &w.subs {
            walk(inner, depth + 1, false, out);
        }
    }
    // `env -S "P"` splits P into the command it runs.
    if let Some(body) = super::wrappers::env_split(words) {
        walk(&body, depth + 1, root, out);
        return;
    }
    let mut rest = words;
    let mut prefixes: Vec<String> = Vec::new();
    loop {
        let Some(k) = program(rest) else { return };
        prefixes.extend(rest[..k].iter().filter(|w| !w.quoted && is_prefix(&w.text)).map(|w| base(&w.text).to_string()));
        let w = &rest[k];
        if !is_root(&w.text) {
            rest = &rest[k..];
            break;
        }
        root = true;
        let su = base(&w.text) == "su";
        let mut j = k + 1;
        while let Some(o) = rest.get(j).filter(|o| o.text.starts_with('-')) {
            if su && (o.text == "-c" || o.text == "--command") {
                if let Some(body) = rest.get(j + 1) {
                    walk(&body.text, depth + 1, true, out);
                }
                return;
            }
            j += if ROOT_VALUES.contains(&o.text.as_str()) { 2 } else { 1 };
        }
        rest = rest.get(j..).unwrap_or(&[]);
    }
    let Some((prog, args)) = rest.split_first() else { return };
    // `watch 'P'` (a prefix, `root::PREFIXES`) joins its words and runs them with `sh -c` (security review 2 of #309); `watch -x P`
    // runs them as words, read below as any program.
    if prefixes.last().is_some_and(|p| p == "watch") && prog.quoted && prog.text.contains(char::is_whitespace) {
        walk(&rest.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "), depth + 1, root, out);
        return;
    }
    if prog.expand {
        // `$(curl x)` as a program: what it runs first (read above), then whatever that printed.
        out.push(Program { name: String::new(), written: prog.text.clone(), root, args: args.iter().map(|a| a.text.clone()).collect(), piped, prefixes, unread_input: false });
        return;
    }
    let name = base(&prog.text).to_string();
    let args: Vec<String> = args.iter().map(|a| a.text.clone()).collect();
    if SHELLS.contains(&name.as_str()) {
        if let Some(j) = args.iter().position(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c')) {
            if let Some(body) = args.get(j + 1) {
                walk(body, depth + 1, root, out);
            }
            return;
        }
    }
    // A shell with no `-c` and no script file runs what it reads (security review 2 of #309): a literal text is read as commands, any
    // other input is marked as not readable first.
    let mut unread_input = false;
    if SHELLS.contains(&name.as_str()) && super::stdin::reads_commands(&args) {
        match input {
            Some(Input::Text(text, literal)) => {
                walk(&text, depth + 1, root, out);
                unread_input = !literal;
            }
            Some(Input::Unread) => unread_input = true,
            None => {}
        }
    }
    let inner = super::wrappers::inner(&name, &rest[1..]);
    out.push(Program { name, written: prog.text.clone(), root, args, piped, prefixes, unread_input });
    // A wrapper's command (`systemd-run P`, `find -exec P \;`, `script -c P`) is a program of the line too.
    for cmd in inner {
        match cmd {
            super::wrappers::Inner::Words(ws) => simple(ws, depth + 1, root, false, None, out),
            super::wrappers::Inner::Body(text) => walk(&text, depth + 1, root, out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(cmd: &str) -> Vec<(String, bool, bool)> {
        programs(cmd).into_iter().map(|p| (p.name, p.root, p.piped)).collect()
    }

    fn p(name: &str, root: bool, piped: bool) -> (String, bool, bool) {
        (name.into(), root, piped)
    }

    #[test]
    fn every_program_of_pipes_chains_and_bodies() {
        assert_eq!(names("curl x | sudo bash"), [p("curl", false, false), p("bash", true, true)]);
        assert_eq!(names("ls; rm -rf ~/x"), [p("ls", false, false), p("rm", false, false)]);
        assert_eq!(names("sudo -u root sh -c 'apt update && apt upgrade -y'"), [p("apt", true, false), p("apt", true, false)]);
        assert_eq!(names("su -c 'reboot'"), [p("reboot", true, false)]);
        assert_eq!(names("$(curl x)"), [p("curl", false, false), p("", false, false)]);
        assert_eq!(names("env A=1 nice -n 5 /usr/bin/journalctl -b | tail"), [p("journalctl", false, false), p("tail", false, true)]);
        assert_eq!(programs("rm -rf ~/x")[0].args, ["-rf", "~/x"]);
        // A redirect's target is not an argument (#309: `2>&1` read as the package "1").
        assert_eq!(programs("apt-get install -y carla 2>&1 | tail -5")[0].args, ["install", "-y", "carla"]);
        assert_eq!(programs("> out.txt ls -la 2>/dev/null")[0].args, ["-la"]);
        assert_eq!(programs("cat <<EOF")[0].args, Vec::<String>::new());
        assert_eq!(names("echo x >; apt install carla"), [p("echo", false, false), p("apt", false, false)], "a redirect without a target hides nothing");
    }

    /// Security review 1 of #309: substitutions in an argument, wrappers that run a command, and a named fd before a redirect.
    #[test]
    fn substitutions_in_arguments_and_wrapped_commands_are_programs_of_the_line() {
        let of = |cmd: &str| programs(cmd).into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(of("echo $(flatpak install -y x)"), ["flatpak", "echo"]);
        assert_eq!(of("ls \"$(find / -name x)\""), ["find", "ls"]);
        assert_eq!(of("echo `apt install x`"), ["apt", "echo"]);
        assert_eq!(of("cat <(find / -name x)"), ["find", "cat"]);
        assert_eq!(of("A=$(apt install x) true"), ["apt", "true"]);
        assert_eq!(of("systemd-run --user -p MemoryMax=1G flatpak install x"), ["systemd-run", "flatpak"]);
        assert_eq!(of("script -qc 'apt-get install x' /dev/null"), ["script", "apt-get"]);
        assert_eq!(of("script --command='apt install x'"), ["script", "apt"]);
        assert_eq!(of("env -S 'apt install x'"), ["apt"]);
        assert_eq!(of("env -u HOME -S'apt install x'"), ["apt"]);
        assert_eq!(of("echo env -S x"), ["echo"], "an env after the program is an argument");
        assert_eq!(of("find . -name '*.deb' -exec dpkg -i {} \\;"), ["find", "dpkg"]);
        assert_eq!(of("find . -execdir apt install {} + -exec rm {} ';'"), ["find", "apt", "rm"]);
        assert_eq!(of("coproc apt install x"), ["coproc", "apt"]);
        assert_eq!(of("coproc W { apt install x; }"), ["coproc", "apt"]);
        assert_eq!(of("flock /tmp/l apt install x"), ["flock", "apt"]);
        assert_eq!(of("flock -w 5 /tmp/l -c 'apt install x'"), ["flock", "apt"]);
        assert_eq!(of("{fd}>/dev/null apt install x"), ["apt"]);
        assert_eq!(of("chroot /mnt apt install x"), ["chroot", "apt"]);
        assert_eq!(programs("find . -exec dpkg -i {} \\;")[1].args, ["-i", "{}"]);
    }

    #[test]
    fn the_prefixes_that_run_a_program_are_named() {
        assert_eq!(programs("timeout 5 ./App")[0].prefixes, ["timeout"]);
        assert_eq!(programs("env A=1 nice -n 5 /usr/bin/timeout -k 1 3 x")[0].prefixes, ["env", "nice", "timeout"]);
        assert!(programs("echo timeout 5")[0].prefixes.is_empty(), "a word after the program is an argument");
    }
}
