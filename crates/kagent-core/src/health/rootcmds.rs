//! The commands shown for the owner to copy. They are text: nothing here is ever run, and nothing
//! here mentions a container volume.

use super::model::OwnerCmd;
use crate::platform::PackageManager;

fn cmd(text: &str, root: bool, why: &str) -> OwnerCmd {
    OwnerCmd { text: text.into(), root, why: why.into() }
}

pub fn coredump_cmds() -> Vec<OwnerCmd> {
    vec![
        cmd("sudo find /var/lib/systemd/coredump -type f -mtime +7 -delete", true, "removes core dumps older than 7 days"),
        cmd("printf '[Coredump]\\nMaxUse=1G\\nKeepFree=2G\\nExternalSizeMax=64M\\n' | sudo tee /etc/systemd/coredump.conf.d/kagent-limit.conf", true, "caps the dumps to come (the folder /etc/systemd/coredump.conf.d must exist: sudo mkdir -p it first)"),
    ]
}

pub fn failed_system_cmd() -> Vec<OwnerCmd> {
    vec![cmd("sudo systemctl reset-failed", true, "clears the failed state of the system units (look at why they failed first)")]
}

pub fn crash_report_cmds() -> Vec<OwnerCmd> {
    vec![cmd("sudo find /var/crash -type f -mtime +7 -delete", true, "removes crash reports older than 7 days, also those of other users")]
}

pub fn journal_cmds() -> Vec<OwnerCmd> {
    vec![cmd("sudo journalctl --vacuum-size=500M", true, "keeps the newest 500 MB of the journals")]
}

pub fn pkgcache_cmds(pm: PackageManager) -> Vec<OwnerCmd> {
    match pm {
        PackageManager::Apt => vec![cmd("sudo apt-get clean", true, "removes downloaded .deb files")],
        PackageManager::Dnf => vec![cmd("sudo dnf clean packages", true, "removes downloaded packages")],
        PackageManager::Pacman => vec![cmd("sudo paccache -rk2", true, "keeps the two newest versions of each package (paccache is in pacman-contrib)")],
        PackageManager::Unknown => vec![],
    }
}

/// Build cache and dangling images only: the container volumes are never named.
pub fn container_cmds(tool: &str) -> Vec<OwnerCmd> {
    match tool {
        "docker" => vec![cmd("docker builder prune", false, "removes the build cache"), cmd("docker image prune", false, "removes dangling images (not the ones a container or a tag uses)")],
        "podman" => vec![cmd("podman image prune", false, "removes dangling images (not the ones a container or a tag uses)")],
        _ => vec![],
    }
}

pub fn trash_cmd() -> Vec<OwnerCmd> {
    vec![cmd("gio trash --empty", false, "empties the trash for good")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_command_touches_a_volume_or_prunes_everything() {
        let all: Vec<OwnerCmd> = ["docker", "podman"].iter().flat_map(|t| container_cmds(t)).collect();
        assert!(all.len() >= 3);
        for c in &all {
            for bad in ["volume", "system prune", " -a", "--all", "-af"] {
                assert!(!c.text.contains(bad) && !c.why.contains("volume"), "{} has {bad}", c.text);
            }
            assert!(!c.root, "the container commands need no root");
        }
    }

    #[test]
    fn the_package_cache_command_follows_the_manager() {
        assert!(pkgcache_cmds(PackageManager::Apt)[0].text.contains("apt-get clean"));
        assert!(pkgcache_cmds(PackageManager::Dnf)[0].text.contains("dnf clean"));
        assert!(pkgcache_cmds(PackageManager::Pacman)[0].text.contains("paccache"));
        assert!(pkgcache_cmds(PackageManager::Unknown).is_empty());
        for c in coredump_cmds().iter().chain(&journal_cmds()).chain(&failed_system_cmd()).chain(&crash_report_cmds()) {
            assert!(c.root && c.text.contains("sudo"), "{}", c.text);
        }
    }
}
