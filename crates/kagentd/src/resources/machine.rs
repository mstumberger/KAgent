//! The machine's numbers: `/proc/<pid>/status`, `/proc/meminfo` and `nvidia-smi` through the existing readers. A number that cannot
//! be read is `None`, never 0.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::gpu::{self, Gpu};
use kagent_core::platform::procmem::parse_status_mem;

use crate::local_models::runtime::machine::{parse_compute_apps, ppid_of_stat, SMI_APPS};

/// What a test answers for `nvidia-smi`, by its first argument.
pub type FakeSmi = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub struct Machine {
    pub proc_root: PathBuf,
    /// `None`: this machine's own `nvidia-smi` and cards.
    pub smi: Option<FakeSmi>,
}

/// One process that may hold something.
#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub ppid: u32,
    pub args: Vec<String>,
}

impl Machine {
    pub fn system() -> Self {
        Self { proc_root: PathBuf::from("/proc"), smi: None }
    }

    pub async fn gpus(&self) -> Vec<Gpu> {
        match &self.smi {
            Some(f) => gpu::parse_nvidia_smi_all(&f(gpu::NVIDIA_ARGS[0]).unwrap_or_default()),
            None => gpu::probe_all().await,
        }
    }

    /// `(pid, MB)` of the programs that hold graphics memory; `None` when `nvidia-smi` gave no answer.
    pub async fn gpu_apps(&self) -> Option<Vec<(u32, u64)>> {
        let text = match &self.smi {
            Some(f) => f(SMI_APPS[0]),
            None if std::env::var("KAGENT_GPU").is_ok_and(|v| v == "none") => None,
            None => gpu::nvidia_smi(&SMI_APPS).await,
        };
        text.map(|t| parse_compute_apps(&t))
    }

    fn file(&self, pid: u32, name: &str) -> Option<String> {
        std::fs::read_to_string(self.proc_root.join(pid.to_string()).join(name)).ok()
    }

    /// `(VmRSS, VmSwap)` in MB of a process.
    pub fn memory_of(&self, pid: u32) -> (Option<u64>, Option<u64>) {
        let status = self.file(pid, "status").and_then(|t| parse_status_mem(&t));
        let mb = |kb: Option<u64>| kb.map(|k| k / 1024);
        status.map_or((None, None), |s| (mb(s.rss_kb), mb(s.swap_kb)))
    }

    pub fn name_of(&self, pid: u32) -> Option<String> {
        self.file(pid, "status").and_then(|t| parse_status_mem(&t)).map(|s| s.name)
    }

    /// `(available, swap used, swap total)` in MB.
    pub fn meminfo(&self) -> (Option<u64>, Option<u64>, Option<u64>) {
        let text = std::fs::read_to_string(self.proc_root.join("meminfo")).unwrap_or_default();
        let kb = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok());
        let (total, free) = (kb("SwapTotal:"), kb("SwapFree:"));
        (gpu::parse_meminfo_available_mb(&text), total.zip(free).map(|(t, f)| t.saturating_sub(f) / 1024), total.map(|t| t / 1024))
    }

    /// Every process with its parent and arguments (data: nothing of it is run or shown beyond a model's id).
    pub fn processes(&self) -> Vec<Process> {
        let dir = std::fs::read_dir(&self.proc_root).into_iter().flatten().flatten();
        dir.filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let ppid = ppid_of_stat(&self.file(pid, "stat")?)?;
            let args = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
            Some(Process { pid, ppid, args: args.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect() })
        })
        .collect()
    }

    /// Wait (at most 10 s) for the model processes to end, so that what comes after is measured without them.
    pub async fn wait_gone(&self, pids: &[u32]) {
        for _ in 0..100 {
            if !pids.iter().any(|p| self.proc_root.join(p.to_string()).exists()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// The daemon's free heap goes back to the system, where the C library can do that.
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim takes no pointer and only returns free memory of the allocator.
    unsafe {
        libc::malloc_trim(0);
    }
}
