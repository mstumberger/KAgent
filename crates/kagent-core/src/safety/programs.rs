//! The programs a command line runs (tools.md section 5), for what is said of it out loud (voice.md section 12, the review of
//! 2026-12-17): every program of its pipes and chains, of the `-c` bodies of shells and of `$(...)` run as a program, past keywords,
//! assignments and prefixes, each with whether it runs as root and its arguments. Reads with the scanner's lexer; it says what it
//! reads, it decides nothing (the assessment is `scan`).

use super::lex::{lex, Tok, Word};
use super::root::{base, is_root, program};
use super::scan::{Scan, SHELLS};

/// Nested bodies deeper than this are not read.
const MAX_DEPTH: usize = 4;

/// One program a command line runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Its base name; empty for a program the line builds at run time (`$(...)`, a variable).
    pub name: String,
    /// It runs as root (`sudo`, `doas`, `pkexec`, `run0`, `su` before it, or inside such a body).
    pub root: bool,
    /// The words after it.
    pub args: Vec<String>,
    /// It reads what the command before it in a pipe wrote.
    pub piped: bool,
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
    let mut words: Vec<Word> = Vec::new();
    let mut piped = false;
    let mut target = false;
    for t in lex(cmd, depth, &mut scan) {
        match t {
            // The word after a redirect is its target (`2>&1`, `> f`, a here-document's delimiter), not an argument.
            Tok::Word(w) => {
                if target {
                    target = false;
                } else {
                    words.push(w);
                }
            }
            Tok::Op { pipe } => {
                // A redirect with no target before an operator (odd text) never hides the next command's program.
                target = false;
                simple(&std::mem::take(&mut words), depth, root, piped, out);
                piped = pipe;
            }
            Tok::Redir(_) => target = true,
        }
    }
    simple(&words, depth, root, piped, out);
}

/// Options of the root programs that take a value (`sudo -u user`).
const ROOT_VALUES: &[&str] = &["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U", "--user", "--group"];

fn simple(words: &[Word], depth: usize, mut root: bool, piped: bool, out: &mut Vec<Program>) {
    let mut rest = words;
    loop {
        let Some(k) = program(rest) else { return };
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
    if prog.expand {
        // `$(curl x)` as a program: what it runs first, then whatever that printed.
        for inner in &prog.subs {
            walk(inner, depth + 1, root, out);
        }
        out.push(Program { name: String::new(), root, args: args.iter().map(|a| a.text.clone()).collect(), piped });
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
    out.push(Program { name, root, args, piped });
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
}
