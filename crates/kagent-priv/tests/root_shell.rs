//! The root shell of the helper (priv-ops.md section 7): hidden characters and a dry run are refused. Against a fake
//! system; nothing runs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_priv::ops::handle;
use kagent_priv::system::{RunOutput, System};
use serde_json::{json, Value};

#[derive(Default)]
struct Fake {
    gate: bool,
    runs: Vec<Vec<String>>,
}

impl System for Fake {
    fn read(&self, _p: &Path) -> Option<String> {
        None
    }
    fn exists(&self, p: &Path) -> bool {
        self.gate && p == Path::new("/etc/kagent/allow-root-shell")
    }
    fn canonicalize(&self, p: &Path) -> Option<PathBuf> {
        Some(p.to_path_buf())
    }
    fn is_symlink(&self, _p: &Path) -> bool {
        false
    }
    fn write(&mut self, _p: &Path, _c: &str, _m: u32) -> std::io::Result<()> {
        Ok(())
    }
    fn remove(&mut self, _p: &Path) -> std::io::Result<()> {
        Ok(())
    }
    fn run(&mut self, argv: &[String], _t: Duration) -> RunOutput {
        self.runs.push(argv.to_vec());
        RunOutput { exit: Some(0), ..Default::default() }
    }
    fn kill(&mut self, _pid: i32, _s: &str) -> Result<(), String> {
        Ok(())
    }
    fn caller_home(&self) -> Option<PathBuf> {
        None
    }
    fn now_stamp(&self) -> String {
        "0".into()
    }
}

fn go(sys: &mut Fake, req: Value) -> Value {
    serde_json::to_value(handle(&req.to_string(), sys)).unwrap()
}

fn code(v: &Value) -> &str {
    v["code"].as_str().unwrap_or("")
}

/// Security review F3 and risk 3: the root shell refuses hidden characters and has no dry run.
#[test]
fn the_root_shell_refuses_hidden_characters_and_a_dry_run() {
    let mut s = Fake { gate: true, ..Default::default() };
    for cmd in ["ls\rrm -rf /", "echo a\nrm x", "ls\t-la", "ls \u{1b}[2K", "echo \u{202e}fdp", "ls\u{200b}", "rm\u{2066}x", "a\u{feff}"] {
        let r = go(&mut s, json!({"op": "shell_root", "command": cmd}));
        assert_eq!(code(&r), "invalid_input", "{cmd:?}");
        assert!(r["message"].as_str().unwrap().contains("hidden or direction-changing"));
    }
    let r = go(&mut s, json!({"op": "shell_root", "command": "id -u", "dryRun": true}));
    assert_eq!(code(&r), "invalid_input");
    assert!(s.runs.is_empty(), "nothing ran");
    assert!(go(&mut s, json!({"op": "shell_root", "command": "id -u"}))["ok"].as_bool().unwrap(), "a plain command runs");
}
