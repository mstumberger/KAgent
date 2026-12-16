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

/// The kernels that are neither the running one nor the newest installed one, one row each: the release, the packages (for the
/// command) and the space they hold. A release with no image package is not a kernel (a header set shared by flavours).
pub fn old_kernels(pkgs: &[KernelPkg], running: &str) -> Vec<Leftover> {
    let mut releases: Vec<&str> = pkgs.iter().filter(|p| p.image).map(|p| p.release.as_str()).collect();
    releases.sort_by_key(|r| version_key(r));
    releases.dedup();
    let Some(newest) = releases.last().copied() else { return Vec::new() };
    releases
        .into_iter()
        .filter(|r| *r != newest && *r != running)
        .map(|r| {
            let own: Vec<&KernelPkg> = pkgs.iter().filter(|p| p.release == r).collect();
            Leftover { name: r.to_string(), detail: own.iter().map(|p| p.package.as_str()).collect::<Vec<_>>().join(" "), bytes: own.iter().map(|p| p.bytes).sum() }
        })
        .collect()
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
                Ran::Out(o) => Probe::ok(cmd, old_kernels(&parse(&o), running)),
                // dpkg-query says "no packages found" for a pattern that matches nothing and still lists the others.
                Ran::Failed { text, .. } => match parse(&text) {
                    pkgs if !pkgs.is_empty() => Probe::ok(cmd, old_kernels(&pkgs, running)),
                    _ => Probe::na(cmd, failure(&text)),
                },
            }
        }
        PackageManager::Pacman => collect_pacman(r, running, modules).await,
        PackageManager::Unknown => Probe::na("old kernels", "the package manager is not known"),
    }
}

async fn collect_pacman(r: &dyn Runner, running: &str, modules: &Path) -> Probe<Vec<Leftover>> {
    let cmd = "pacman -Qo /usr/lib/modules/<release>";
    let Ok(rd) = std::fs::read_dir(modules) else { return Probe::na(cmd, format!("{} cannot be read", modules.display())) };
    let mut dirs: Vec<String> = rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| release_ok(n)).collect();
    dirs.sort_by_key(|d| version_key(d));
    let Some(newest) = dirs.last().cloned() else { return Probe::ok(cmd, Vec::new()) };
    let mut rows = Vec::new();
    for d in dirs.iter().filter(|d| **d != newest && d.as_str() != running) {
        let path = modules.join(d);
        // `pacman -Qo` says which package owns a path and fails for a path no package owns: a leftover of a kernel that was removed.
        match r.run(&["pacman", "-Qqo", &path.to_string_lossy()]).await {
            Ran::Missing(p) => return Probe::na(cmd, format!("{p} is not installed")),
            Ran::Failed { .. } => rows.push(Leftover { name: d.clone(), detail: String::new(), bytes: walk::size_of(&path, None).bytes }),
            Ran::Out(_) => {}
        }
    }
    Probe::ok(cmd, rows)
}
