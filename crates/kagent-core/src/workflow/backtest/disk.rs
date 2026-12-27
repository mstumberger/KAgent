//! The two figures of disk a backtest uses (workflows.md section 32.5): what is free where the project is, and about how much a checkout
//! of it takes. A figure that cannot be read is `None`, never a number.

use std::path::Path;

use super::super::gitrun::is_commit_id;

pub const GIB: u64 = 1 << 30;

/// The free space of the filesystem a path is on (tests give their own: they never fill a disk).
pub trait DiskFree: Send + Sync {
    fn free_bytes(&self, path: &Path) -> Option<u64>;
}

/// `df -Pk`.
pub struct Df;

impl DiskFree for Df {
    fn free_bytes(&self, path: &Path) -> Option<u64> {
        let out = crate::footprint::std_command("df").arg("-Pk").arg("--").arg(path).env("LC_ALL", "C").output().ok()?;
        out.status.success().then_some(())?;
        available_of(&String::from_utf8_lossy(&out.stdout))
    }
}

/// The `Available` column of the one line of `df -Pk`, in bytes.
fn available_of(out: &str) -> Option<u64> {
    out.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok()?.checked_mul(1024)
}

/// The bytes of the files of the commit `rev` of the project: about what each replay checks out.
pub fn checkout_bytes(project: &str, rev: &str) -> Option<u64> {
    // Only a commit id is given to git: nothing that could be read as an option or a name.
    if !is_commit_id(rev) {
        return None;
    }
    let mut cmd = crate::gitsafe::command(Path::new(project), "ls-tree", &["-r", "-l", "--full-tree", rev]).ok()?;
    let out = cmd.env("LC_ALL", "C").output().ok()?;
    out.status.success().then_some(())?;
    // `<mode> <type> <id> <size>\t<path>`; a submodule's size is `-`.
    Some(String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split_once('\t')?.0.split_whitespace().nth(3)?.parse::<u64>().ok()).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_available_column_of_df_is_read_and_nothing_is_guessed() {
        let out = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n/dev/nvme0n1p2   959786032 765460000 145500000      85% /\n";
        assert_eq!(available_of(out), Some(145_500_000 * 1024));
        assert_eq!(available_of("Filesystem\n"), None);
        assert_eq!(available_of("h\n/dev/x - - - - /\n"), None);
    }

    #[test]
    fn only_a_commit_id_is_given_to_git() {
        assert_eq!(checkout_bytes(env!("CARGO_MANIFEST_DIR"), "HEAD"), None);
        assert_eq!(checkout_bytes(env!("CARGO_MANIFEST_DIR"), "--all"), None);
    }
}
