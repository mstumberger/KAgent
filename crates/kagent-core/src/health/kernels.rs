//! Old kernels (docs/specs/health.md section 2, `disk:kernels`). Read-only: only the listing commands run, through the `Runner`
//! (and a look at the modules folder for pacman); the removal commands are shown for the owner (`rootcmds::kernel_cmds`) and
//! are never run. The running kernel and the newest installed one are never listed.

use std::path::Path;

use super::collect::{Ran, Runner};
use super::model::*;
use super::walk;
use crate::platform::packages::version_key;
use crate::platform::PackageManager;

/// Where the kernels' modules live (the running kernel's folder is `/usr/lib/modules/$(uname -r)`).
pub const MODULES_DIR: &str = "/usr/lib/modules";

/// `dpkg-query` with the status, name, version and installed size (KiB) of the kernel packages.
const DPKG: [&str; 6] = ["dpkg-query", "-W", "-f=${db:Status-Abbrev}\\t${Package}\\t${Version}\\t${Installed-Size}\\n", "linux-image-*", "linux-modules-*", "linux-headers-*"];
/// `rpm -qa` with the name, `version-release.arch` and size in bytes.
const RPM: [&str; 5] = ["rpm", "-qa", "--qf", "%{NAME}\\t%{VERSION}-%{RELEASE}.%{ARCH}\\t%{SIZE}\\n", "kernel*"];

/// A release is safe to put into a command: letters, digits and `. _ + ~ -`, starting with a digit.
fn release_ok(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "._+~-".contains(c))
}

/// The release a package name ends with: the part after a `-` (or the whole) that starts like a kernel version, `digits.digits`.
/// `7.0.0-44-generic` is one; so is the end of `nvidia-580-open-7.0.0-44-generic` (a module package of a driver), not `580-open-...`.
fn release_in(rest: &str) -> Option<&str> {
    let starts = |s: &str| {
        let major = s.chars().take_while(char::is_ascii_digit).count();
        major > 0 && s[major..].starts_with('.') && s[major + 1..].starts_with(|c: char| c.is_ascii_digit())
    };
    std::iter::once(0).chain(rest.match_indices('-').map(|(i, _)| i + 1)).map(|i| &rest[i..]).find(|s| starts(s)).filter(|s| release_ok(s))
}

/// One package of one kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelPkg {
    /// `6.8.0-45-generic` (apt), `6.11.4-301.fc41.x86_64` (dnf): what `uname -r` prints for that kernel.
    pub release: String,
    pub package: String,
    pub bytes: u64,
    /// The package holds the kernel itself (an image), not only its modules or headers.
    pub image: bool,
}

/// `dpkg-query -W -f='${db:Status-Abbrev}\t${Package}\t${Version}\t${Installed-Size}\n' 'linux-image-*' ...`: the installed (`ii`) packages
/// named after a release. A package that was removed with its configuration left (`rc`) or is only known (`un`) holds no space.
pub fn parse_dpkg_kernels(out: &str) -> Vec<KernelPkg> {
    const PREFIXES: [(&str, bool); 5] = [("linux-image-unsigned-", true), ("linux-image-", true), ("linux-modules-extra-", false), ("linux-modules-", false), ("linux-headers-", false)];
    out.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            if c.len() < 4 || c[0].trim() != "ii" {
                return None;
            }
            let (rest, image) = PREFIXES.iter().find_map(|(p, image)| c[1].strip_prefix(p).map(|r| (r, *image)))?;
            // A driver's module package (`linux-modules-nvidia-580-open-<release>`) belongs to the kernel it ends with; an image must be named by the release only.
            let release = release_in(rest).filter(|r| !image || *r == rest)?;
            let kib: u64 = c[3].trim().parse().ok()?;
            Some(KernelPkg { release: release.to_string(), package: c[1].to_string(), bytes: kib * 1024, image })
        })
        .collect()
}

/// `rpm -qa --qf '%{NAME}\t%{VERSION}-%{RELEASE}.%{ARCH}\t%{SIZE}\n' 'kernel*'`: the kernel packages (not the tools or the headers).
pub fn parse_rpm_kernels(out: &str) -> Vec<KernelPkg> {
    const NAMES: [(&str, bool); 6] = [("kernel", true), ("kernel-core", true), ("kernel-modules", false), ("kernel-modules-core", false), ("kernel-modules-extra", false), ("kernel-devel", false)];
    out.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').map(str::trim).collect();
            if c.len() < 3 {
                return None;
            }
            let image = NAMES.iter().find(|(n, _)| *n == c[0])?.1;
            let bytes: u64 = c[2].parse().ok()?;
            release_ok(c[1]).then(|| KernelPkg { release: c[1].to_string(), package: format!("{}-{}", c[0], c[1]), bytes, image })
        })
        .collect()
}

/// The flavour of a release: `generic` in `6.8.0-45-generic`, `lts` in `6.6.8-1-lts`, `debug` in `6.11.4-301.fc41.x86_64+debug`; none
/// (empty) for `6.11.4-301.fc41.x86_64` and `6.11.4-arch1-1`, whose last part starts with a digit or has digits in it.
pub fn flavour(release: &str) -> &str {
    if let Some((_, f)) = release.rsplit_once('+') {
        return f;
    }
    match release.rsplit_once('-') {
        Some((_, f)) if f.starts_with(|c: char| c.is_ascii_alphabetic()) && f.chars().all(|c| c.is_ascii_alphabetic()) => f,
        _ => "",
    }
}

fn running_unknown(running: &str) -> String {
    if running.trim().is_empty() {
        "the running kernel cannot be read, and it could be one of the old ones".into()
    } else {
        format!("the running kernel ({running}) is not one of the installed ones, and it could be one of the old ones")
    }
}

/// The releases (sorted, once each) other than the running one and the newest of each flavour, or the reason the running kernel is not
/// known among `releases`: then it could be in the list, so no list is made.
fn old_releases<'a>(mut releases: Vec<&'a str>, running: &str) -> Result<Vec<&'a str>, String> {
    releases.sort_by_key(|r| version_key(r));
    releases.dedup();
    if running.is_empty() || !releases.contains(&running) {
        return Err(running_unknown(running));
    }
    let newest: Vec<&str> = releases.iter().filter_map(|r| releases.iter().rev().find(|o| flavour(o) == flavour(r))).copied().collect();
    Ok(releases.into_iter().filter(|r| *r != running && !newest.contains(r)).collect())
}

/// The kernels that are neither the running one nor the newest installed one of their flavour (`generic`, `lowlatency`, ...), one row
/// each: the release, the packages (for the command) and the space they hold. A release with no image package is not a kernel (a header
/// set shared by flavours). When `running` is not one of the installed kernels the list is an error: the running one could be in it.
pub fn old_kernels(pkgs: &[KernelPkg], running: &str) -> Result<Vec<Leftover>, String> {
    let releases: Vec<&str> = pkgs.iter().filter(|p| p.image).map(|p| p.release.as_str()).collect();
    if releases.is_empty() {
        return Ok(Vec::new());
    }
    Ok(old_releases(releases, running)?
        .into_iter()
        .map(|r| {
            let own: Vec<&KernelPkg> = pkgs.iter().filter(|p| p.release == r).collect();
            Leftover { name: r.to_string(), detail: own.iter().map(|p| p.package.as_str()).collect::<Vec<_>>().join(" "), bytes: own.iter().map(|p| p.bytes).sum() }
        })
        .collect())
}

fn failure(text: &str) -> String {
    format!("the command failed: {}", text.lines().find(|l| !l.trim().is_empty()).unwrap_or("no output").chars().take(160).collect::<String>())
}

/// The old kernels of this machine: by the package manager's own listing (apt, dnf), or for pacman the modules folders of kernels no
/// package owns any more (pacman keeps one version of each kernel package, so what is left behind is a folder). `running` is the
/// release `uname -r` prints.
pub async fn collect_kernels(r: &dyn Runner, pm: PackageManager, running: &str, modules: &Path) -> Probe<Vec<Leftover>> {
    match pm {
        PackageManager::Apt | PackageManager::Dnf => {
            let (cmd, argv) = if pm == PackageManager::Apt { ("dpkg-query -W linux-image-* linux-modules-* linux-headers-*", &DPKG[..]) } else { ("rpm -qa kernel*", &RPM[..]) };
            let parse = |t: &str| if pm == PackageManager::Apt { parse_dpkg_kernels(t) } else { parse_rpm_kernels(t) };
            match r.run(argv).await {
                Ran::Missing(p) => Probe::na(cmd, format!("{p} is not installed")),
                Ran::Out(o) => listed(cmd, old_kernels(&parse(&o), running)),
                // dpkg-query says "no packages found" for a pattern that matches nothing and still lists the others.
                Ran::Failed { text, .. } => match parse(&text) {
                    pkgs if !pkgs.is_empty() => listed(cmd, old_kernels(&pkgs, running)),
                    _ => Probe::na(cmd, failure(&text)),
                },
            }
        }
        PackageManager::Pacman => collect_pacman(r, running, modules).await,
        PackageManager::Unknown => Probe::na("old kernels", "the package manager is not known"),
    }
}

fn listed(cmd: &str, rows: Result<Vec<Leftover>, String>) -> Probe<Vec<Leftover>> {
    match rows {
        Ok(rows) => Probe::ok(cmd, rows),
        Err(why) => Probe::na(cmd, why),
    }
}

async fn collect_pacman(r: &dyn Runner, running: &str, modules: &Path) -> Probe<Vec<Leftover>> {
    let cmd = "pacman -Qo /usr/lib/modules/<release>";
    let Ok(rd) = std::fs::read_dir(modules) else { return Probe::na(cmd, format!("{} cannot be read", modules.display())) };
    let dirs: Vec<String> = rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| release_ok(n)).collect();
    if dirs.is_empty() {
        return Probe::ok(cmd, Vec::new());
    }
    let old = match old_releases(dirs.iter().map(String::as_str).collect(), running) {
        Ok(old) => old,
        Err(why) => return Probe::na(cmd, why),
    };
    let mut rows = Vec::new();
    for d in old {
        let path = modules.join(d);
        // `pacman -Qo` says which package owns a path and fails (exit 1, "No package owns <path>") for a path no package owns: a leftover of a
        // kernel that was removed. Any other failure (a locked database, a timeout, another language) says nothing about the folder.
        match r.run(&["pacman", "-Qqo", &path.to_string_lossy()]).await {
            Ran::Missing(p) => return Probe::na(cmd, format!("{p} is not installed")),
            Ran::Failed { code: Some(1), text } if text.contains("No package owns") => rows.push(Leftover { name: d.to_string(), detail: String::new(), bytes: walk::size_of(&path, None).bytes }),
            Ran::Failed { text, .. } => return Probe::na(cmd, failure(&text)),
            Ran::Out(_) => {}
        }
    }
    Probe::ok(cmd, rows)
}
