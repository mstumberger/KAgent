//! The fake `gh` of the readiness tests (pr-readiness.md section 10). It records each argv (one argument per line, then `--`) into
//! `calls`, the environment it was started with (from `/proc`, exactly, without what a shell adds) into `env`, its working folder into
//! `cwd` and its stdin into `stdin`, all in its own folder. Then it plays the scene of its folder: prints `stdout` and `stderr` when
//! those files are there and exits with the number in `code` (0 when absent). A test can add a tail of its own (`exec /bin/sleep 5`).
//! It reads nothing from its environment: the runner clears it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Runner, ProgramSource};
use crate::local_models::router_binary::Binary;

pub struct FakeGh {
    pub dir: tempfile::TempDir,
    pub program: PathBuf,
}

impl FakeGh {
    pub fn new(tail: &str) -> FakeGh {
        let dir = tempfile::Builder::new().prefix("kp-pr-").tempdir().unwrap();
        let program = dir.path().join("gh");
        let body = format!(
            "#!/bin/sh\nd=$(dirname \"$0\")\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> \"$d/calls\"; done\nprintf -- '--\\n' >> \"$d/calls\"\n\
             tr '\\000' '\\n' < /proc/$$/environ > \"$d/env\"\npwd > \"$d/cwd\"\ncat > \"$d/stdin\"\n{tail}\n\
             [ -f \"$d/stdout\" ] && cat \"$d/stdout\"\n[ -f \"$d/stderr\" ] && cat \"$d/stderr\" >&2\nexit $(cat \"$d/code\" 2>/dev/null || echo 0)\n"
        );
        kagent_core::testkit::write_program(&program, body);
        FakeGh { dir, program }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// The next answer: stdout, stderr and the exit code.
    pub fn scene(&self, stdout: &str, stderr: &str, code: i32) {
        std::fs::write(self.path().join("stdout"), stdout).unwrap();
        std::fs::write(self.path().join("stderr"), stderr).unwrap();
        std::fs::write(self.path().join("code"), code.to_string()).unwrap();
    }

    /// Each call's argv, in order.
    pub fn calls(&self) -> Vec<Vec<String>> {
        let text = std::fs::read_to_string(self.path().join("calls")).unwrap_or_default();
        let mut out = vec![Vec::new()];
        for l in text.lines() {
            if l == "--" {
                out.push(Vec::new());
            } else {
                out.last_mut().unwrap().push(l.to_string());
            }
        }
        out.pop();
        out
    }

    pub fn recorded(&self, name: &str) -> String {
        std::fs::read_to_string(self.path().join(name)).unwrap_or_default()
    }

    pub fn source(&self) -> ProgramSource {
        let p = self.program.clone();
        Arc::new(move || Binary::Found(p.clone()))
    }

    /// A runner over this fake with an empty base environment and a cwd folder inside the fake's folder.
    pub fn runner(&self) -> Runner {
        Runner::new(self.source(), self.path().join("cwd-folder"), Vec::new(), None).unwrap()
    }
}
