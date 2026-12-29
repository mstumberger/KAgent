//! The shell script a line runs, read before it runs (kubernetes.md section 8; security work): `sh x.sh`, `. x.sh`, `sh < x.sh`, `./x.sh`.
//! Nothing of it is kept or shown. A script in another language, and one that a script calls, are not read.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::super::scan::SHELLS;
use super::super::shape::{Cmd, Line};
use super::super::Program;
use super::{base, mentions};
use crate::agent::hooks::protect::{command_folder, resolve};

/// The part of a script that is read.
const READ_MAX: u64 = 1024 * 1024;
/// At most this many words of one command are taken for its script.
const WORDS_MAX: usize = 8;

/// Whether a script the line runs names a cluster program. One that is not there (yet) is judged by the words of the line, which may write it.
pub(super) fn runs(text: &str, parsed: &[Program], line: &Line, cwd: Option<&str>) -> bool {
    let mut folders = vec![command_folder(cwd)];
    for c in line.cmds.iter().filter(|c| matches!(c.name.as_str(), "cd" | "pushd")) {
        if let Some(to) = c.args.iter().find(|w| !w.text.starts_with('-')) {
            folders.push(resolve(&to.text, &folders[0]));
        }
    }
    let judged = |file: &str, only_shell: bool| match folders.iter().filter_map(|f| read(&resolve(file, f))).reduce(|a, b| a + "\n" + &b) {
        Some(script) => (!only_shell || starts_a_shell(&script)) && names_one(&script),
        None => mentions(text),
    };
    line.cmds.iter().any(|c| given(c).iter().any(|f| judged(f, false))) || parsed.iter().any(|p| p.written.contains('/') && judged(&p.written, true))
}

/// The files a shell is given to run: its words that are no option, and what it reads. With `-c` it runs a text, which is read elsewhere.
fn given(c: &Cmd) -> Vec<&str> {
    let sourced = matches!(c.name.as_str(), "." | "source");
    if !(sourced || SHELLS.contains(&c.name.as_str())) || c.args.iter().any(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains('c')) {
        return Vec::new();
    }
    c.args.iter().filter(|w| !w.text.starts_with('-')).take(WORDS_MAX).chain(&c.reads).map(|w| w.text.as_str()).collect()
}

/// The first part of a regular file; `None`: there is none, or it cannot be read.
fn read(path: &Path) -> Option<String> {
    let real: PathBuf = std::fs::canonicalize(path).ok()?;
    if !std::fs::metadata(&real).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&real).ok()?.take(READ_MAX).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `#!/bin/sh`, `#!/usr/bin/env -S bash -e`.
fn starts_a_shell(script: &str) -> bool {
    script.lines().next().and_then(|l| l.strip_prefix("#!")).is_some_and(|l| l.split_whitespace().any(|w| SHELLS.contains(&base(w))))
}

fn names_one(script: &str) -> bool {
    script.lines().filter(|l| !l.trim_start().starts_with('#')).any(mentions)
}
