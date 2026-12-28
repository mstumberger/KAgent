//! Echo cancellation for one session (voice-audio.md section 3): PipeWire's echo-cancel module is loaded with `pactl` when the session
//! starts, the capture comes from its source and the playback goes to its sink (the reference), and the module is unloaded when the
//! session ends, when the session task is dropped or panics (`Drop`), and, for what a crash left, at the daemon's start (`sweep`).
//! Without it the session is half duplex (`duplex.rs`).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use kagent_core::platform::audio::{self, AEC_SINK, AEC_SOURCE};

/// How long the two nodes get to appear after the module was loaded.
const NODES_WITHIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(100);
const PACTL_WITHIN: Duration = Duration::from_secs(5);
/// The unload of a dropped module gets this long.
const DROP_WITHIN: Duration = Duration::from_secs(2);

/// How a session hears itself, or does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Echo {
    /// The module runs: barge-in works on speakers.
    Cancelled,
    /// No module: frames are silenced while KAgent speaks, so barge-in is off. `why` says what is missing.
    HalfDuplex { why: String },
}

impl Echo {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Echo::Cancelled => "cancel",
            Echo::HalfDuplex { .. } => "half-duplex",
        }
    }

    /// The sentence of the Voice view.
    pub(super) fn sentence(&self) -> String {
        match self {
            Echo::Cancelled => "Echo cancellation is on.".into(),
            Echo::HalfDuplex { why } => format!("No echo cancellation ({why}): barge-in is off, headphones recommended."),
        }
    }
}

/// The loaded module. Dropping it unloads it.
pub(super) struct Aec {
    pactl: PathBuf,
    index: u32,
    unloaded: bool,
}

/// Run `pactl` with `args`: its standard output, or its first line of error.
async fn pactl(program: &Path, args: &[String]) -> Result<String, String> {
    let mut c = kagent_core::footprint::tokio_command(program);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let out = match tokio::time::timeout(PACTL_WITHIN, c.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("pactl did not run: {e}")),
        Err(_) => return Err("pactl did not answer".into()),
    };
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let line = String::from_utf8_lossy(&out.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    Err(if line.is_empty() { format!("pactl failed ({})", out.status) } else { line })
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

impl Aec {
    /// Load the module for a session and wait until its two nodes are there.
    pub(super) async fn load(program: &Path, mic: &str, speaker: &str) -> Result<Aec, String> {
        let out = pactl(program, &audio::aec_load_args(mic, speaker)?).await?;
        let index = audio::parse_module_index(&out).ok_or("pactl did not say which module it loaded")?;
        let aec = Aec { pactl: program.to_path_buf(), index, unloaded: false };
        let waited = tokio::time::Instant::now();
        loop {
            let sources = pactl(program, &args(&["list", "short", "sources"])).await.unwrap_or_default();
            let sinks = pactl(program, &args(&["list", "short", "sinks"])).await.unwrap_or_default();
            if audio::lists_node(&sources, AEC_SOURCE) && audio::lists_node(&sinks, AEC_SINK) {
                return Ok(aec);
            }
            if waited.elapsed() >= NODES_WITHIN {
                // `aec` is dropped here: the module is unloaded.
                return Err("the echo-cancel nodes did not appear".into());
            }
            tokio::time::sleep(POLL).await;
        }
    }

    #[cfg(test)]
    pub(super) fn index(&self) -> u32 {
        self.index
    }

    /// Unload the module and wait for it.
    pub(super) async fn unload(mut self) {
        self.unloaded = true;
        let _ = pactl(&self.pactl, &args(&["unload-module", &self.index.to_string()])).await;
    }
}

impl Drop for Aec {
    /// The task that held it was dropped or panicked: unload, off the async worker (a thread of its own) and within 2 s (the program is
    /// killed after that), so no module outlives the session and no worker waits for `pactl`.
    fn drop(&mut self) {
        if self.unloaded {
            return;
        }
        let (program, index) = (self.pactl.clone(), self.index.to_string());
        std::thread::spawn(move || {
            let Ok(mut child) = kagent_core::footprint::std_command(&program).args(["unload-module", &index]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
            let end = std::time::Instant::now() + DROP_WITHIN;
            while std::time::Instant::now() < end {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// The module and the echo state a session starts with: `enabled` is `voice.echoCancel`, `program` the `pactl` found, if any.
pub(super) async fn begin(program: Option<&Path>, enabled: bool, mic: &str, speaker: &str) -> (Option<Aec>, Echo) {
    if !enabled {
        return (None, Echo::HalfDuplex { why: "turned off in Settings -> Voice -> Audio".into() });
    }
    let Some(program) = program else {
        return (None, Echo::HalfDuplex { why: "pactl is not installed".into() });
    };
    match Aec::load(program, mic, speaker).await {
        Ok(aec) => (Some(aec), Echo::Cancelled),
        Err(why) => (None, Echo::HalfDuplex { why }),
    }
}

/// At the daemon's start: unload every echo-cancel module an earlier session of KAgent left (its arguments name `kagent_aec_`). Returns
/// how many were unloaded.
pub(super) async fn sweep(program: &Path) -> usize {
    let Ok(list) = pactl(program, &args(&["list", "short", "modules"])).await else { return 0 };
    let mut n = 0;
    for index in audio::leftover_modules(&list) {
        if pactl(program, &args(&["unload-module", &index.to_string()])).await.is_ok() {
            n += 1;
        }
    }
    n
}
