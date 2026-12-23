//! The training environment (training.md section 9): a Python virtual environment under `<data>/training/env/`, made only after the owner's
//! click. `python3 -m venv` and pip, from PyPI; nothing system-wide, no root. The child gets the short environment of a coder run (no key,
//! no token). The pip cache stays under the data folder; the Hugging Face cache (the trainer's base models, large files) is the models
//! folder's, `<models>/kagent/hf-cache` (models-folder.md section 4).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use super::Training;
use crate::local_models::pull::{Outcome, Refusal};

pub const PACKAGES: [&str; 6] = ["unsloth", "trl", "peft", "bitsandbytes", "datasets", "accelerate"];
/// What the click will fetch, said before it is clicked.
pub const FROM: [&str; 3] = ["pypi.org", "files.pythonhosted.org", "huggingface.co (the base model, when a run starts)"];
pub const SIZE_GB: u32 = 8;

#[derive(Default)]
pub struct Setup {
    pub running: bool,
    pub cancel: Option<CancellationToken>,
    pub error: Option<String>,
    pub tail: Vec<String>,
}

impl Training {
    pub fn env_dir(&self) -> PathBuf {
        self.store.root.join("env")
    }

    pub fn env_ready(&self) -> bool {
        self.env_dir().join("ready.json").is_file() && self.env_dir().join("bin/python").is_file()
    }

    /// The Python of the environment, when it is complete.
    pub fn env_python(&self) -> Option<PathBuf> {
        self.env_ready().then(|| self.env_dir().join("bin/python"))
    }

    /// The environment of a child of the setup (pip): the coders' short list and the pip cache under the data folder. No model files.
    fn pip_env(&self) -> Vec<(String, String)> {
        let cache = self.store.root.join("cache");
        let extra: Vec<(String, String)> = [("PIP_CACHE_DIR", cache.join("pip"))].iter().map(|(k, v)| (k.to_string(), v.display().to_string())).chain([("PIP_DISABLE_PIP_VERSION_CHECK".to_string(), "1".to_string()), ("PIP_NO_INPUT".to_string(), "1".to_string()), ("PYTHONUNBUFFERED".to_string(), "1".to_string())]).collect();
        crate::coders::env::build(std::env::vars(), &extra)
    }

    /// The environment of the trainer: the setup's and `HF_HOME`, the folder of its base models, in the models folder through the guard
    /// (an error when that folder is not ready: nothing is downloaded then).
    pub(crate) fn child_env(&self) -> Result<Vec<(String, String)>, String> {
        let root = self.host.models_root()?;
        let hf = root.own(Path::new("hf-cache")).map_err(|r| r.to_string())?;
        let mut env = self.pip_env();
        env.retain(|(k, _)| k != "HF_HOME");
        env.push(("HF_HOME".to_string(), hf.display().to_string()));
        Ok(env)
    }

    /// `env` of `GET /api/training`.
    pub fn env_view(&self) -> Value {
        let s = self.setup.lock().unwrap();
        let state = if s.running { "running" } else if self.env_ready() { "ready" } else if s.error.is_some() { "failed" } else { "none" };
        json!({"state": state, "dir": self.env_dir(), "packages": PACKAGES, "from": FROM, "sizeGb": SIZE_GB, "error": s.error, "tail": s.tail.iter().rev().take(12).rev().collect::<Vec<_>>(), "python": self.settings.read().unwrap().training_config().python,
               "needs": "Python 3 with venv and pip. The GGUF export of the trained model also needs a C compiler and cmake."})
    }

    /// `POST /api/training/env/setup`: the click.
    pub fn setup_env(self: &Arc<Self>) -> Outcome<()> {
        if self.env_ready() {
            return Err(Refusal::Conflict("the training environment is already set up".into()));
        }
        let cancel = CancellationToken::new();
        {
            let mut s = self.setup.lock().unwrap();
            if s.running {
                return Err(Refusal::Conflict("the setup is already running".into()));
            }
            *s = Setup { running: true, cancel: Some(cancel.clone()), error: None, tail: vec!["starting".into()] };
        }
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.run_setup(&cancel).await;
            let mut s = me.setup.lock().unwrap();
            s.running = false;
            s.cancel = None;
            match result {
                Ok(()) => s.tail.push("ready".into()),
                Err(e) => {
                    s.tail.push(format!("failed: {e}"));
                    s.error = Some(e);
                    let _ = std::fs::remove_dir_all(me.env_dir());
                }
            }
        });
        Ok(())
    }

    /// `DELETE /api/training/env/setup`.
    pub fn cancel_setup(&self) -> Outcome<()> {
        let s = self.setup.lock().unwrap();
        match &s.cancel {
            Some(c) => {
                c.cancel();
                Ok(())
            }
            None => Err(Refusal::Conflict("no setup is running".into())),
        }
    }

    fn tail(&self, line: &str) {
        let mut s = self.setup.lock().unwrap();
        s.tail.push(line.chars().take(300).collect());
        if s.tail.len() > 200 {
            s.tail.drain(..100);
        }
    }

    async fn run_setup(&self, cancel: &CancellationToken) -> Result<(), String> {
        let python = self.settings.read().unwrap().training_config().python;
        let env = self.env_dir();
        std::fs::create_dir_all(&self.store.root).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(self.store.root.join("cache")).map_err(|e| e.to_string())?;
        self.tail(&format!("{python} -m venv {}", env.display()));
        self.child(&[python, "-m".into(), "venv".into(), env.display().to_string()], cancel).await.map_err(|e| format!("the environment could not be made: {e}"))?;
        let py = env.join("bin/python").display().to_string();
        let mut install = vec![py.clone(), "-m".into(), "pip".into(), "install".into()];
        install.extend(PACKAGES.iter().map(|p| p.to_string()));
        self.tail(&format!("pip install {}", PACKAGES.join(" ")));
        self.child(&install, cancel).await.map_err(|e| format!("pip failed: {e}"))?;
        self.child(&[py, "-m".into(), "pip".into(), "show".into(), "unsloth".into(), "trl".into(), "peft".into()], cancel).await.map_err(|e| format!("the packages are not there: {e}"))?;
        let ready = json!({"packages": PACKAGES, "at": chrono::Utc::now()});
        super::store::write_atomic(&env.join("ready.json"), &ready.to_string()).map_err(|e| e.to_string())
    }

    /// One command of the setup, its lines into the tail.
    async fn child(&self, argv: &[String], cancel: &CancellationToken) -> Result<(), String> {
        let mut child = crate::coders::runner::spawn(argv, &self.pip_env(), Path::new(&self.store.root)).map_err(|e| format!("{} could not be started: {e}", argv[0]))?;
        drop(child.stdin.take());
        let pid = child.id().unwrap_or(0);
        let mut out = BufReader::new(child.stdout.take().expect("piped")).lines();
        let mut err = BufReader::new(child.stderr.take().expect("piped")).lines();
        let (mut out_open, mut err_open) = (true, true);
        while out_open || err_open {
            tokio::select! {
                line = out.next_line(), if out_open => match line {
                    Ok(Some(l)) => self.tail(&l),
                    _ => out_open = false,
                },
                line = err.next_line(), if err_open => match line {
                    Ok(Some(l)) => self.tail(&l),
                    _ => err_open = false,
                },
                _ = cancel.cancelled() => {
                    crate::coders::runner::kill(pid).await;
                    let _ = child.wait().await;
                    return Err("cancelled".into());
                }
            }
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        status.success().then_some(()).ok_or_else(|| format!("{} ended with {}", argv[0], status.code().map_or("a signal".to_string(), |c| format!("code {c}"))))
    }
}
