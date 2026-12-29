//! The private copy of a kubeconfig one call works with (kubernetes.md section 4; security work): the sign-in check and the read both get it,
//! so what was checked is what kubectl uses. It is on the token guard's list while it is there and removed when the call ends.

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kagent_core::agent::hooks::protect::kube::{hold, release};

use super::settings::{check_file, FILE_MAX};

#[derive(Debug)]
pub struct Copy {
    folder: PathBuf,
    file: PathBuf,
}

impl Copy {
    /// The kubeconfig `raw` of the settings, checked on the file that was opened, and copied.
    pub fn of(raw: &str) -> Result<Self, String> {
        let (_, file) = check_file(raw)?;
        let mut bytes = Vec::new();
        file.take(FILE_MAX).read_to_end(&mut bytes).map_err(|_| format!("the kubeconfig {raw} cannot be read"))?;
        let base = std::fs::canonicalize(std::env::temp_dir()).map_err(|_| "there is no temporary folder for a copy of the kubeconfig".to_string())?;
        let folder = base.join(format!("kagent-kube-{}", uuid::Uuid::new_v4()));
        // kubectl reads `KUBECONFIG` as a list split at `:`.
        if folder.to_str().is_none_or(|p| p.contains(':')) {
            return Err("the temporary folder has a name kubectl cannot take".into());
        }
        // From here on the value cleans up after itself, also when the write fails.
        let copy = Self { file: folder.join("kubeconfig"), folder };
        hold(&copy.folder);
        copy.write(&bytes).map_err(|_| "a copy of the kubeconfig could not be written".to_string())?;
        Ok(copy)
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::DirBuilder::new().mode(0o700).create(&self.folder)?;
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&self.file)?.write_all(bytes)
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.folder) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(folder = %self.folder.display(), "the copy of a kubeconfig could not be removed: {e}");
            }
        }
        release(&self.folder);
    }
}
