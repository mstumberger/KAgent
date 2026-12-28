//! Where an installed release is (docs/specs/install.md section 2): the daemon finds its web files and skills there, the Gateway the app's APK.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The release folder of `exe` when this is an installed release: `<release>/bin/<exe>` with the marker file that `scripts/install.sh`
/// writes (`<release>/.kagent-release`), and neither the release folder, its `bin` folder nor the marker writable by group or others.
/// A `../` place without the marker does not count: a folder somebody else can write is not where the web files and skills come from.
pub fn installed_release(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let release = bin.parent()?;
    let tight = |p: &Path| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o022 == 0).unwrap_or(false);
    let marker = release.join(".kagent-release");
    (marker.is_file() && tight(&marker) && tight(release) && tight(bin)).then(|| release.to_path_buf())
}
