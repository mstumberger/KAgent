//! The commands shown for the owner to copy. They are text: nothing here is ever run, and nothing
//! here mentions a container volume.

use super::model::{Leftover, OwnerCmd};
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

/// Unused flatpak runtimes: the system installation needs root, the user one does not. Shown, never run.
pub fn flatpak_cmds(rows: &[Leftover]) -> Vec<OwnerCmd> {
    let mut v = vec![];
    if rows.iter().any(|r| r.detail == "system") {
        v.push(cmd("sudo flatpak uninstall --unused --system", true, "asks first, then removes the runtimes of the system installation that no app uses"));
    }
    if rows.iter().any(|r| r.detail == "user") {
        v.push(cmd("flatpak uninstall --unused --user", false, "asks first, then removes the runtimes of your own installation that no app uses"));
    }
    v
}

/// One removal per disabled snap revision; a name or revision with an odd character is not named in a command.
pub fn snap_cmds(rows: &[Leftover]) -> Vec<OwnerCmd> {
    let ok = |s: &str, extra: bool| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || (extra && (c == '-' || c == '_')));
    rows.iter()
        .filter(|r| ok(&r.name, true) && ok(&r.detail, false))
        .take(20)
        .map(|r| cmd(&format!("sudo snap remove {} --revision {}", r.name, r.detail), true, "removes this disabled revision; the current revision stays"))
        .collect()
}

/// One removal per old kernel, by the package manager's own command (apt, dnf) or, for pacman, the leftover modules folder of a kernel no
/// package owns any more. Shown, never run: the running and the newest kernel are never in `rows`. A name that is not plain is not
/// put into a command.
pub fn kernel_cmds(pm: PackageManager, rows: &[Leftover]) -> Vec<OwnerCmd> {
    let plain = |s: &str| !s.is_empty() && s.split(' ').all(|p| p.chars().all(|c| c.is_ascii_alphanumeric() || "._+~-:".contains(c)) && !p.starts_with('-'));
    rows.iter()
        .filter(|r| plain(&r.name) && (r.detail.is_empty() || plain(&r.detail)))
        .take(10)
        .filter_map(|r| match pm {
            PackageManager::Apt => Some(cmd(&format!("sudo apt-get remove --purge {}", r.detail), true, "removes this kernel and its modules; the running and the newest kernel stay (apt autoremove may then take what only they needed)")),
            PackageManager::Dnf => Some(cmd(&format!("sudo dnf remove {}", r.detail), true, "removes this kernel and its modules; the running and the newest kernel stay")),
            PackageManager::Pacman => Some(cmd(&format!("sudo rm -r -- /usr/lib/modules/{}", r.name), true, "removes the modules folder that no package owns any more (the kernel itself is already gone)")),
            PackageManager::Unknown => None,
        })
        .filter(|c| !c.text.ends_with("remove --purge ") && !c.text.ends_with("dnf remove "))
        .collect()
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
    fn leftover_commands_name_only_what_the_listing_found() {
        let l = |n: &str, d: &str| Leftover { name: n.into(), detail: d.into(), bytes: 1 };
        let f = flatpak_cmds(&[l("a.B//1", "system"), l("c.D//2", "user")]);
        assert_eq!((f[0].text.as_str(), f[0].root), ("sudo flatpak uninstall --unused --system", true));
        assert_eq!((f[1].text.as_str(), f[1].root), ("flatpak uninstall --unused --user", false));
        assert_eq!(flatpak_cmds(&[l("a.B//1", "user")]).len(), 1);
        let s = snap_cmds(&[l("core22", "1122"), l("evil; rm -rf ~", "1"), l("x", "1 2")]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].text, "sudo snap remove core22 --revision 1122");
        assert!(s[0].root);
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
