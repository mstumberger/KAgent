//! The proof that a placed build is the one asked for and runs here (local-models.md section 13F.7 steps 4 and 5): `--version` names
//! the tag's number and `--list-devices` shows a device of the backend. Only a build that passed its digest, the guarded unpack and the
//! trust walk is ever run. What it prints is data: read up to 64 KB, cut and scrubbed before it is shown, never logged raw.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use super::detect::shown;
use super::Backend;
use crate::local_models::router_cards::parse_devices;

const TIMEOUT: Duration = Duration::from_secs(10);
const CAP: u64 = 64 * 1024;

pub const CUDA_REBOOT: &str = "CUDA did not start: the driver may need a reboot (look for Xid in `journalctl -k`). The build is kept unused; press Set up again after a reboot.";

/// `bin <arg>`, see `run_args`; the proof's own limits (64 KB per stream).
pub async fn run(bin: &Path, arg: &str) -> Result<String, String> {
    let (status, text) = run_args(bin, &[arg], CAP).await?;
    if status.success() {
        return Ok(text);
    }
    Err(format!("llama-server {arg} failed (exit {}): {}", status.code().map_or("?".into(), |c| c.to_string()), last_line(&text)))
}

/// The environment such a program gets: the router's allow list (`coders::env`, no `LD_*`, `GGML_*` or `LLAMA_ARG_*`) of `vars`, a plain terminal.
pub fn env_of(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    crate::coders::env::build(vars, &[])
}

/// `bin args...` for a question (`--version`, `--list-devices`, `--help`), never as a server (local-models.md section 13F.7): the
/// current folder is the folder of the binary itself (llama.cpp's ggml loads `libggml-<backend>-*.so` from the executable's folder AND
/// from the current folder, so the daemon's working folder must never be it), the environment is cleared and then only the router's
/// allow list, no input, its own process group (killed whole after `TIMEOUT`), stdout and stderr together, each up to `cap` bytes.
pub async fn run_args(bin: &Path, args: &[&str], cap: u64) -> Result<(std::process::ExitStatus, String), String> {
    run_args_within(bin, args, cap, TIMEOUT).await
}

pub(crate) async fn run_args_within(bin: &Path, args: &[&str], cap: u64, timeout: Duration) -> Result<(std::process::ExitStatus, String), String> {
    let folder = bin.parent().ok_or("llama-server has no folder")?;
    let mut cmd = kagent_core::footprint::tokio_command(bin);
    cmd.args(args).env_clear().envs(env_of(std::env::vars())).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("llama-server could not be started ({})", e.kind()))?;
    let pid = child.id().unwrap_or(0);
    let (mut out, mut err) = (child.stdout.take().ok_or("no output")?, child.stderr.take().ok_or("no output")?);
    let work = async {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let (mut capped_out, mut capped_err) = ((&mut out).take(cap), (&mut err).take(cap));
        let (ra, rb) = tokio::join!(capped_out.read_to_end(&mut a), capped_err.read_to_end(&mut b));
        ra.and(rb).map_err(|e| e.to_string())?;
        let status = child.wait().await.map_err(|e| e.to_string())?;
        Ok::<_, String>((status, format!("{}\n{}", String::from_utf8_lossy(&a), String::from_utf8_lossy(&b))))
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(e)) => Err(format!("llama-server {} could not be read ({e})", args.join(" "))),
        Err(_) => {
            // The whole group: a child the program started does not outlive it.
            if pid > 1 {
                kagent_core::tools::exec::kill_group(pid, "KILL");
            }
            Err(format!("llama-server {} took longer than {} seconds and was stopped", args.join(" "), timeout.as_secs()))
        }
    }
}

/// The last line that says something, as it may be shown.
pub fn last_line(text: &str) -> String {
    shown(text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it said nothing").trim(), 200)
}

/// Whether `--version` names build `n`: a word `version:` or `build` followed by exactly that number.
pub fn names_build(out: &str, n: u32) -> bool {
    let words: Vec<&str> = out.split_whitespace().collect();
    words.windows(2).any(|w| matches!(w[0], "version:" | "build") && w[1].trim_end_matches([',', ';']).parse::<u32>().ok() == Some(n) && w[1].trim_end_matches([',', ';']).bytes().all(|b| b.is_ascii_digit()))
}

/// `--list-devices` shows a device of `backend` (the CPU build needs none), or the words of why not.
pub fn devices_ok(out: &str, backend: Backend) -> Result<(), String> {
    let Some(prefix) = backend.device_prefix() else { return Ok(()) };
    let ours = parse_devices(out).iter().any(|d| d.name.strip_prefix(prefix).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    if ours {
        return Ok(());
    }
    if prefix == "CUDA" && out.contains("ggml_cuda_init: failed") {
        return Err(CUDA_REBOOT.into());
    }
    Err(format!("llama-server found no {prefix} device: {}", last_line(out)))
}

/// Steps 4 and 5 of section 13F.7 on a build placed at `bin`.
pub async fn prove(bin: &Path, build: u32, backend: Backend) -> Result<(), String> {
    let said = run(bin, "--version").await?;
    if !names_build(&said, build) {
        return Err(format!("this llama-server says it is not build {build}: {}", last_line(&said)));
    }
    devices_ok(&run(bin, "--list-devices").await?, backend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_number_is_a_whole_word() {
        assert!(names_build("version: 13435 (0c93da0d7)\nbuilt with GNU 13.3.0 for Linux x86_64\n", 13435));
        assert!(names_build("llama-server build 13435\n", 13435));
        for other in ["version: 134350 (x)", "version: 1343 (x)", "13435", "version: b13435", "", "version:13435", "build 13435x"] {
            assert!(!names_build(other, 13435), "{other}");
        }
    }

    /// The device lines and the failure's words are recorded on this machine (plan 1.2 step 5); the lines around them are written.
    #[test]
    fn devices_of_the_backend_and_the_cuda_failure() {
        let ok = "ggml_cuda_init: found 2 CUDA devices:\nAvailable devices:\n  CUDA0: NVIDIA GeForce RTX 3060 (11909 MiB, 11673 MiB free)\n  CUDA1: NVIDIA GeForce RTX 3060 (11907 MiB, 9725 MiB free)\n";
        assert_eq!(devices_ok(ok, Backend::Cuda128), Ok(()));
        let failed = "ggml_cuda_init: failed to initialize CUDA: unknown error\nAvailable devices:\n  (none)\n";
        assert_eq!(devices_ok(failed, Backend::Cuda128), Err(CUDA_REBOOT.into()));
        let e = devices_ok(ok, Backend::Vulkan).unwrap_err();
        assert!(e.starts_with("llama-server found no Vulkan device"), "{e}");
        assert_eq!(devices_ok("", Backend::Cpu), Ok(()));
        assert!(devices_ok("  CUDAx: fake (1 MiB, 1 MiB free)\n", Backend::Cuda135).is_err());
    }
}
