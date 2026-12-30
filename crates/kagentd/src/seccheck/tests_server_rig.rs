//! A fake `ssh` for the server check: it records its arguments, environment and standard input and plays a canned answer. No test starts
//! the real ssh, and the home is a temporary folder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_core::testkit::write_program;

use super::server_rows::{self, Rows};
use super::server_ssh::Ssh;
use super::checks::Outcome;
use super::settings::{Kind, Target};
use super::test_rig::{rig, Rig};

pub struct Fake {
    pub dir: PathBuf,
    pub ssh: Ssh,
}

/// What one start of the fake saw.
pub struct Call {
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub input: String,
}

/// The body every fake starts with: a numbered folder per call with what it was given. `$d` is that folder, `$T` the run's token when
/// the input has one.
fn recording(dir: &Path) -> String {
    format!(
        "#!/bin/sh\nn=0\nwhile ! mkdir '{0}'/call$n 2>/dev/null; do n=$((n+1)); done\nd='{0}'/call$n\nprintf '%s\\0' \"$@\" > $d/arguments\ncat /proc/$$/environ > $d/environment\ncat > $d/input\nT=$(sed -n '1s/^T=//p' $d/input)\n",
        dir.display()
    )
}

/// The runner as a test sees it: the program `<dir>/bin/ssh`, a temporary home, a hostile daemon environment.
pub fn ssh_in(dir: &Path) -> Ssh {
    let env = |k: &str, v: &str| (OsString::from(k), OsString::from(v));
    let home = dir.join("home");
    let daemon_env = vec![
        env("HOME", home.to_str().unwrap()), env("USER", "owner"), env("SSH_AUTH_SOCK", "/nonexistent/agent.sock"), env("PATH", "/nonexistent/bin"),
        env("SSH_ASKPASS", "/nonexistent/askpass"), env("LD_PRELOAD", "/nonexistent/evil.so"), env("GIT_SSH", "/nonexistent/git-ssh"), env("DISPLAY", ":0"), env("LANG", "de_DE.UTF-8"),
    ];
    Ssh { programs: vec![dir.join("bin/ssh")], daemon_env, time: Duration::from_secs(20) }
}

impl Fake {
    /// `play` is shell that runs after the recording.
    pub fn new(dir: &Path, play: &str) -> Self {
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let fake = Self { dir: dir.to_path_buf(), ssh: ssh_in(dir) };
        fake.plays(play);
        fake
    }

    pub fn plays(&self, play: &str) {
        let program = self.dir.join("bin/ssh");
        let _ = std::fs::remove_file(&program);
        write_program(&program, format!("{}{play}\n", recording(&self.dir)));
    }

    pub fn calls(&self) -> Vec<Call> {
        let mut out = Vec::new();
        while let Ok(input) = std::fs::read(self.dir.join(format!("call{}/input", out.len()))) {
            let d = self.dir.join(format!("call{}", out.len()));
            let split = |name: &str| std::fs::read(d.join(name)).unwrap().split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect::<Vec<_>>();
            let environment = split("environment").iter().filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
            out.push(Call { arguments: split("arguments"), environment, input: String::from_utf8_lossy(&input).into_owned() });
        }
        out
    }
}

/// The rows as the script would print them, under a token of the test.
pub fn rows(given: &[(&str, i32, &str)]) -> Rows {
    let answer: String = given.iter().map(|(id, status, text)| format!("@t b {id}\n{text}\n\n@t e {id} {status}\n")).collect();
    server_rows::parse(&answer, "t")
}

/// Shell for the fake that prints these rows with the token of the run.
pub fn prints(given: &[(&str, i32, &str)]) -> String {
    given.iter().map(|(id, status, text)| format!("echo \"@$T b {id}\"\ncat <<'KAGENT_ROW'\n{text}\n\nKAGENT_ROW\necho \"@$T e {id} {status}\"\n")).collect()
}

/// A rig with a proven server target: the proof read answers right, the check connection prints `given`.
pub async fn proven(given: &[(&str, i32, &str)]) -> (Rig, Fake, Target) {
    let r = rig();
    let fake = Fake::new(r.dir.path(), "printf ''");
    let t = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    let token = r.sec.store.proof(&t).unwrap().token;
    fake.plays(&server_play(&token, given));
    r.sec.verify(&t.id, "owner").await.unwrap();
    (r, fake, t)
}

/// The proof line for the proof script, else the rows.
pub fn server_play(token: &str, given: &[(&str, i32, &str)]) -> String {
    format!("if [ -z \"$T\" ]; then echo 'kagent-check={token}'; exit 0; fi\n{}", prints(given))
}

/// One run of a check, to its end.
pub async fn ran(r: &Rig, t: &Target, check: &str) -> Outcome {
    r.sec.start(&t.id, check, "owner").await.unwrap().done.await.unwrap().outcome
}
