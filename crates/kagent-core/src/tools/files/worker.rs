//! `read_file`, `list_dir` and `search_files` of a workflow worker (workflows.md section 29.6, security work): a relative path is the
//! task folder's, what is opened is checked by its real path against the deny list, and a search runs on the folder that was opened
//! and checked (`/proc/<daemon>/fd/<n>`), so a swap between the check and the search leads nowhere.

use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

use crate::sandbox::confine;
use crate::sandbox::worker::WorkerBox;

/// What a worker opened: the open file or folder, its real path, and the path a child process reaches it by.
pub(super) struct Opened {
    pub file: std::fs::File,
    pub real: PathBuf,
}

impl Opened {
    /// The folder as a program the daemon starts reaches it: through the daemon's own open descriptor, not by its name.
    pub fn child_path(&self) -> String {
        format!("/proc/{}/fd/{}", std::process::id(), self.file.as_raw_fd())
    }

    /// The same folder as this process reaches it.
    pub fn own_path(&self) -> PathBuf {
        confine::fd_path(&self.file)
    }
}

fn open_now(wbox: &WorkerBox, typed: &str, holding: bool) -> Result<Opened, String> {
    let path = confine::resolve(&wbox.root, typed, &crate::tools::xdg::home());
    let (file, real) = confine::open_read(&path, &wbox.forbidden, holding)?;
    Ok(Opened { file, real })
}

/// Open `typed` for a worker; `holding`: a folder that holds a denied path is refused too (a search). On a blocking thread.
pub(super) async fn open(wbox: &WorkerBox, typed: &str, holding: bool) -> Result<Opened, String> {
    let (wbox, typed) = (wbox.clone(), typed.to_string());
    tokio::task::spawn_blocking(move || open_now(&wbox, &typed, holding)).await.map_err(|e| format!("the open did not finish: {e}"))?
}

/// The bytes of a file a worker reads, and its real path; on a blocking thread.
pub(super) async fn read(wbox: &WorkerBox, typed: &str) -> Result<(String, Vec<u8>), String> {
    let (wbox, typed) = (wbox.clone(), typed.to_string());
    tokio::task::spawn_blocking(move || {
        let mut o = open_now(&wbox, &typed, false)?;
        if o.file.metadata().map(|m| m.is_dir()).unwrap_or(false) {
            return Err(format!("{}: a folder, not a file (use list_dir)", o.real.display()));
        }
        let mut bytes = Vec::new();
        o.file.read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", o.real.display()))?;
        Ok((o.real.display().to_string(), bytes))
    })
    .await
    .map_err(|e| format!("the read did not finish: {e}"))?
}
