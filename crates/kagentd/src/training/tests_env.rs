//! The setup of the training environment with a fake python and a fake pip (training.md section 9): nothing is downloaded, and nothing is made
//! before the click.

use std::time::Duration;

use serde_json::json;

use super::tests::{rig, Rig};

/// A python that does what the setup needs: `-m venv DIR` makes a copy of itself in DIR/bin, `-m pip ...` writes down what it was asked.
fn fake_python(dir: &std::path::Path, pip_exit: i32) -> std::path::PathBuf {
    let script = dir.join("fake-python");
    let log = dir.join("fake-python.log");
    kagent_core::testkit::write_program(&script, format!("#!/bin/sh\necho \"$@\" >> '{}'\nif [ \"$1\" = -m ] && [ \"$2\" = venv ]; then mkdir -p \"$3/bin\"; cp \"$0\" \"$3/bin/python\"; chmod +x \"$3/bin/python\"; echo \"created $3\"; exit 0; fi\nif [ \"$1\" = -m ] && [ \"$2\" = pip ] && [ \"$3\" = install ]; then echo \"Collecting $4\"; echo \"warning on stderr\" >&2; exit {pip_exit}; fi\nif [ \"$1\" = -m ] && [ \"$2\" = pip ] && [ \"$3\" = show ]; then echo \"Name: $4\"; exit 0; fi\nexit 2\n", log.display()));
    script
}

fn use_python(r: &Rig, python: &std::path::Path) {
    r.t.settings.write().unwrap().extra.insert("training".into(), json!({"python": python.display().to_string()}));
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never happened: {what}");
}

#[tokio::test]
async fn nothing_is_made_until_the_click_and_the_view_says_what_will_be_fetched() {
    let r = rig();
    let v = r.t.env_view();
    assert_eq!(v["state"], "none");
    assert_eq!(v["sizeGb"], 8);
    assert!(v["from"].as_array().unwrap().iter().any(|f| f == "pypi.org") && v["packages"].as_array().unwrap().iter().any(|p| p == "unsloth"));
    assert!(v["needs"].as_str().unwrap().contains("cmake"));
    assert!(!r.t.env_dir().exists() && !r.t.store.root.join("cache").exists(), "looking is not making");
}

#[tokio::test]
async fn the_setup_makes_a_venv_installs_the_packages_and_is_ready_only_when_pip_finished() {
    let r = rig();
    let python = fake_python(r.dir.path(), 0);
    use_python(&r, &python);
    r.t.setup_env().unwrap();
    assert!(r.t.setup_env().is_err(), "once at a time");
    until("ready", || r.t.env_view()["state"] == "ready").await;
    assert!(r.t.env_ready() && r.t.env_python().unwrap().ends_with("env/bin/python"));
    let log = std::fs::read_to_string(r.dir.path().join("fake-python.log")).unwrap();
    assert!(log.contains("-m venv ") && log.contains("-m pip install unsloth trl peft bitsandbytes datasets accelerate") && log.contains("-m pip show unsloth trl peft"), "{log}");
    assert!(r.t.env_view()["tail"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("warning on stderr")), "stderr is in the tail too");
    assert!(r.t.setup_env().is_err(), "already set up");
    assert!(r.t.store.root.join("env/ready.json").is_file());
}

#[tokio::test]
async fn a_failed_pip_leaves_no_half_made_environment_and_says_why() {
    let r = rig();
    let python = fake_python(r.dir.path(), 1);
    use_python(&r, &python);
    r.t.setup_env().unwrap();
    until("failed", || r.t.env_view()["state"] == "failed").await;
    assert!(r.t.env_view()["error"].as_str().unwrap().contains("pip failed"));
    assert!(!r.t.env_dir().exists() && !r.t.env_ready(), "the half-made environment was removed");
}

#[tokio::test]
async fn the_setup_can_be_cancelled_and_a_missing_python_is_a_clear_failure() {
    let r = rig();
    let slow = r.dir.path().join("slow-python");
    kagent_core::testkit::write_program(&slow, "#!/bin/sh\nsleep 30\n");
    use_python(&r, &slow);
    assert!(r.t.cancel_setup().is_err(), "nothing to cancel");
    r.t.setup_env().unwrap();
    until("running", || r.t.setup.lock().unwrap().cancel.is_some()).await;
    r.t.cancel_setup().unwrap();
    until("cancelled", || r.t.env_view()["state"] == "failed").await;
    assert!(r.t.env_view()["error"].as_str().unwrap().contains("cancelled"));
    use_python(&r, std::path::Path::new("/nonexistent/python3"));
    r.t.setup_env().unwrap();
    until("no python", || r.t.env_view()["error"].as_str().is_some_and(|e| e.contains("could not be started"))).await;
}

#[tokio::test]
async fn the_child_has_no_key_and_no_token_and_the_pip_cache_is_under_the_data_folder() {
    let r = rig();
    let env = r.t.child_env().unwrap();
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(names.contains(&"PIP_CACHE_DIR") && names.contains(&"HF_HOME"));
    assert!(!names.iter().any(|n| n.starts_with("KAGENT") || n.contains("TOKEN") || n.contains("KEY") || n.contains("SECRET")), "{names:?}");
    let cache = env.iter().find(|(k, _)| k == "PIP_CACHE_DIR").unwrap().1.clone();
    assert!(cache.starts_with(&r.t.store.root.display().to_string()));
}

#[tokio::test]
async fn the_trainer_hf_home_is_the_folders() {
    let r = rig();
    let env = r.t.child_env().unwrap();
    let hf = env.iter().find(|(k, _)| k == "HF_HOME").unwrap().1.clone();
    let want = r.dir.path().join("models").canonicalize().unwrap().join("kagent/hf-cache");
    assert_eq!(hf, want.display().to_string(), "the base models are fetched into the models folder");
    assert!(want.is_dir(), "made through the guard");
    assert_eq!(env.iter().filter(|(k, _)| k == "HF_HOME").count(), 1);
    assert!(!hf.starts_with(&r.t.store.root.display().to_string()), "not under the data folder any more");
}
