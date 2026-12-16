//! Old kernels: the parsers on the recorded apt listing and on documented dnf output (`samples.rs`), the collectors with a fake `Runner` and a
//! temporary modules folder, the finding and the commands shown. Nothing here removes anything.

use std::collections::HashMap;

use super::collect::*;
use super::kernels::*;
use super::model::*;
use super::samples::*;
use super::tests::Fake;
use crate::platform::PackageManager;

fn apt_machine() -> Fake {
    Fake(HashMap::from([("dpkg-query -W -f=${db:Status-Abbrev}\\t${Package}\\t${Version}\\t${Installed-Size}\\n linux-image-* linux-modules-* linux-headers-*".to_string(), Ran::Out(APT_KERNELS.into()))]))
}

fn rpm_machine() -> Fake {
    Fake(HashMap::from([("rpm -qa --qf %{NAME}\\t%{VERSION}-%{RELEASE}.%{ARCH}\\t%{SIZE}\\n kernel*".to_string(), Ran::Out(RPM_KERNELS.into()))]))
}

#[test]
fn the_recorded_apt_listing_gives_installed_packages_by_release_and_not_removed_ones() {
    let pkgs = parse_dpkg_kernels(APT_KERNELS);
    // `rc` (removed, config left) and `un` (never installed) hold no space and are not read; the meta packages have no release.
    assert!(pkgs.iter().all(|p| !["7.0.0-38-generic", "7.0.0-43-generic"].contains(&p.release.as_str())), "{pkgs:?}");
    assert!(!pkgs.iter().any(|p| p.package == "linux-image-generic" || p.package == "linux-headers-generic" || p.package == "linux-modules-nvidia-580-open-generic"));
    let image = pkgs.iter().find(|p| p.package == "linux-image-7.0.0-42-generic").unwrap();
    assert_eq!((image.release.as_str(), image.bytes, image.image), ("7.0.0-42-generic", 16960 * 1024, true));
    // A driver's module package belongs to the kernel it ends with, and is not an image.
    let nvidia = pkgs.iter().find(|p| p.package == "linux-modules-nvidia-580-open-7.0.0-44-generic").unwrap();
    assert_eq!((nvidia.release.as_str(), nvidia.image), ("7.0.0-44-generic", false));
    // The common headers have a release with no flavour: their own group, never a kernel.
    assert!(pkgs.iter().any(|p| p.package == "linux-headers-7.0.0-42" && p.release == "7.0.0-42" && !p.image));
    assert!(parse_dpkg_kernels("").is_empty() && parse_dpkg_kernels("ii \tlinux-image-x\t1\tnotanumber\n").is_empty());
}

#[tokio::test]
async fn old_kernels_are_not_the_running_one_and_not_the_newest() {
    let p = collect_kernels(&apt_machine(), PackageManager::Apt, "7.0.0-44-generic", std::path::Path::new("/x")).await;
    let rows = p.get().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].name, "7.0.0-42-generic");
    assert_eq!(rows[0].bytes, (16960 + 163700 + 32036) * 1024, "image, modules and headers of that kernel");
    for pkg in ["linux-image-7.0.0-42-generic", "linux-modules-7.0.0-42-generic", "linux-headers-7.0.0-42-generic"] {
        assert!(rows[0].detail.contains(pkg), "{pkg} in {}", rows[0].detail);
    }
    assert!(!rows[0].detail.contains("-44-") && !rows[0].detail.contains("-48-"));
    // Running the newest: the one before it is the old one, and the running kernel is never listed even when it is the oldest.
    let newest = collect_kernels(&apt_machine(), PackageManager::Apt, "7.0.0-48-generic", std::path::Path::new("/x")).await;
    let mut names: Vec<&str> = newest.get().unwrap().iter().map(|r| r.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["7.0.0-42-generic", "7.0.0-44-generic"]);
    let oldest = collect_kernels(&apt_machine(), PackageManager::Apt, "7.0.0-42-generic", std::path::Path::new("/x")).await;
    assert_eq!(oldest.get().unwrap().iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["7.0.0-44-generic"], "never the running kernel, never the newest");
    // One kernel installed: nothing is old.
    let one = Fake(HashMap::from([("dpkg-query -W -f=${db:Status-Abbrev}\\t${Package}\\t${Version}\\t${Installed-Size}\\n linux-image-* linux-modules-* linux-headers-*".to_string(), Ran::Out("ii \tlinux-image-6.8.0-45-generic\t6.8.0-45.45\t14000\n".into()))]));
    assert!(collect_kernels(&one, PackageManager::Apt, "6.8.0-45-generic", std::path::Path::new("/x")).await.get().unwrap().is_empty());
}

#[tokio::test]
async fn dnf_kernels_are_read_from_rpm_by_version_release_and_arch() {
    // from documentation, not recorded (samples.rs)
    let pkgs = parse_rpm_kernels(RPM_KERNELS);
    assert!(pkgs.iter().all(|p| p.release.ends_with(".x86_64")) && !pkgs.iter().any(|p| p.package.starts_with("kernel-headers") || p.package.starts_with("kernel-tools")));
    let p = collect_kernels(&rpm_machine(), PackageManager::Dnf, "6.11.7-300.fc41.x86_64", std::path::Path::new("/x")).await;
    let rows = p.get().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "6.11.4-301.fc41.x86_64");
    assert_eq!(rows[0].bytes, 68134912 + 32460800 + 98123776);
    assert!(rows[0].detail.contains("kernel-core-6.11.4-301.fc41.x86_64") && rows[0].detail.contains("kernel-modules-6.11.4-301.fc41.x86_64"));
}

#[tokio::test]
async fn pacman_lists_modules_folders_that_no_package_owns_and_never_the_running_or_newest() {
    // from documentation, not recorded: `pacman -Qqo <path>` fails for a path no package owns.
    let dir = tempfile::tempdir().unwrap();
    for (name, size) in [("6.10.2-arch1-1", 100usize), ("6.11.5-arch1-1", 10), ("6.12.1-arch1-1", 10), ("6.9.1-arch1-1", 50)] {
        let d = dir.path().join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("modules.dep"), vec![b'x'; size * 1024]).unwrap();
    }
    std::fs::create_dir_all(dir.path().join("not a release")).unwrap();
    let key = |n: &str| format!("pacman -Qqo {}/{n}", dir.path().display());
    let machine = Fake(HashMap::from([
        (key("6.10.2-arch1-1"), Ran::Failed { code: Some(1), text: "error: No package owns /usr/lib/modules/6.10.2-arch1-1".into() }),
        (key("6.9.1-arch1-1"), Ran::Out("linux-lts\n".into())),
    ]));
    let p = collect_kernels(&machine, PackageManager::Pacman, "6.11.5-arch1-1", dir.path()).await;
    let rows = p.get().unwrap();
    assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["6.10.2-arch1-1"], "an owned folder, the running one and the newest are not listed");
    assert!(rows[0].bytes >= 100 * 1024 && rows[0].detail.is_empty());
    let none = collect_kernels(&Fake(HashMap::new()), PackageManager::Pacman, "6.11.5-arch1-1", dir.path()).await;
    assert_eq!(none.unavailable.as_deref(), Some("pacman is not installed"));
    assert!(collect_kernels(&machine, PackageManager::Pacman, "x", &dir.path().join("none")).await.unavailable.unwrap().contains("cannot be read"));
}

#[tokio::test]
async fn pacman_failing_for_another_reason_than_no_owner_is_not_available_never_a_leftover() {
    // from documentation, not recorded: `pacman -Qo` says "error: No package owns <path>" (exit 1); a locked or broken database says something else.
    let dir = tempfile::tempdir().unwrap();
    for name in ["6.10.2-arch1-1", "6.11.5-arch1-1", "6.12.1-arch1-1"] {
        std::fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    let key = format!("pacman -Qqo {}/6.10.2-arch1-1", dir.path().display());
    for (code, text) in [(Some(1), "error: failed to initialize alpm library"), (Some(2), "error: No package owns x"), (None, "timed out"), (Some(1), "")] {
        let machine = Fake(HashMap::from([(key.clone(), Ran::Failed { code, text: text.into() })]));
        let p = collect_kernels(&machine, PackageManager::Pacman, "6.11.5-arch1-1", dir.path()).await;
        assert!(p.value.is_none() && p.unavailable.is_some(), "{code:?} {text}: {p:?}");
    }
    let owner_missing = Fake(HashMap::from([(key, Ran::Failed { code: Some(1), text: "error: No package owns /usr/lib/modules/6.10.2-arch1-1".into() })]));
    let p = collect_kernels(&owner_missing, PackageManager::Pacman, "6.11.5-arch1-1", dir.path()).await;
    assert_eq!(p.get().unwrap().len(), 1);
}

#[tokio::test]
async fn an_unknown_running_kernel_makes_the_list_not_available_because_it_could_be_in_it() {
    for running in ["", "7.0.0-99-generic", "7.0.0-44"] {
        let p = collect_kernels(&apt_machine(), PackageManager::Apt, running, std::path::Path::new("/x")).await;
        assert!(p.value.is_none(), "{running:?}: {p:?}");
        assert!(p.unavailable.unwrap().contains("running kernel"));
    }
    let p = collect_kernels(&rpm_machine(), PackageManager::Dnf, "", std::path::Path::new("/x")).await;
    assert!(p.value.is_none() && p.unavailable.unwrap().contains("running kernel"));
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("6.11.5-arch1-1")).unwrap();
    let p = collect_kernels(&none_runner(), PackageManager::Pacman, "6.1.1-arch1-1", dir.path()).await;
    assert!(p.value.is_none() && p.unavailable.unwrap().contains("running kernel"));
}

#[tokio::test]
async fn the_newest_of_every_flavour_is_kept() {
    let listing = "ii \tlinux-image-6.8.0-40-generic\t1\t100\nii \tlinux-image-6.8.0-45-generic\t1\t100\nii \tlinux-image-6.8.0-50-generic\t1\t100\nii \tlinux-image-6.8.0-41-lowlatency\t1\t100\nii \tlinux-image-6.8.0-46-lowlatency\t1\t100\n";
    let m = Fake(HashMap::from([("dpkg-query -W -f=${db:Status-Abbrev}\\t${Package}\\t${Version}\\t${Installed-Size}\\n linux-image-* linux-modules-* linux-headers-*".to_string(), Ran::Out(listing.into()))]));
    let p = collect_kernels(&m, PackageManager::Apt, "6.8.0-50-generic", std::path::Path::new("/x")).await;
    let mut names: Vec<&str> = p.get().unwrap().iter().map(|r| r.name.as_str()).collect();
    names.sort();
    // 46-lowlatency is the newest lowlatency (kept) although 50-generic is newer overall; 41-lowlatency, 40 and 45 generic are old.
    assert_eq!(names, ["6.8.0-40-generic", "6.8.0-41-lowlatency", "6.8.0-45-generic"]);
}

#[tokio::test]
async fn a_machine_without_the_tool_or_with_a_failing_one_is_not_available_never_a_finding() {
    let none = collect_kernels(&Fake(HashMap::new()), PackageManager::Apt, "x", std::path::Path::new("/x")).await;
    assert_eq!(none.unavailable.as_deref(), Some("dpkg-query is not installed"));
    let failed = Fake(HashMap::from([("rpm -qa --qf %{NAME}\\t%{VERSION}-%{RELEASE}.%{ARCH}\\t%{SIZE}\\n kernel*".to_string(), Ran::Failed { code: Some(1), text: "error: cannot open Packages database".into() })]));
    assert!(collect_kernels(&failed, PackageManager::Dnf, "x", std::path::Path::new("/x")).await.unavailable.unwrap().starts_with("the command failed"));
    assert_eq!(collect_kernels(&none_runner(), PackageManager::Unknown, "x", std::path::Path::new("/x")).await.unavailable.as_deref(), Some("the package manager is not known"));
    // dpkg-query exits 1 when one pattern matches nothing and still lists the others: those rows are used.
    let partly = Fake(HashMap::from([("dpkg-query -W -f=${db:Status-Abbrev}\\t${Package}\\t${Version}\\t${Installed-Size}\\n linux-image-* linux-modules-* linux-headers-*".to_string(), Ran::Failed { code: Some(1), text: APT_KERNELS.into() })]));
    assert_eq!(collect_kernels(&partly, PackageManager::Apt, "7.0.0-44-generic", std::path::Path::new("/x")).await.get().unwrap().len(), 1);
}

fn none_runner() -> Fake {
    Fake(HashMap::new())
}

fn row(name: &str, detail: &str) -> Leftover {
    Leftover { name: name.into(), detail: detail.into(), bytes: 300 * 1024 * 1024 }
}

#[test]
fn the_commands_are_shown_per_backend_run_by_nobody_and_never_name_an_odd_package() {
    let apt = super::rootcmds::kernel_cmds(PackageManager::Apt, &[row("7.0.0-42-generic", "linux-image-7.0.0-42-generic linux-modules-7.0.0-42-generic")]);
    assert_eq!(apt.len(), 1);
    assert_eq!(apt[0].text, "sudo apt-get remove --purge linux-image-7.0.0-42-generic linux-modules-7.0.0-42-generic");
    assert!(apt[0].root);
    let dnf = super::rootcmds::kernel_cmds(PackageManager::Dnf, &[row("6.11.4-301.fc41.x86_64", "kernel-core-6.11.4-301.fc41.x86_64 kernel-modules-6.11.4-301.fc41.x86_64")]);
    assert_eq!(dnf[0].text, "sudo dnf remove kernel-core-6.11.4-301.fc41.x86_64 kernel-modules-6.11.4-301.fc41.x86_64");
    let pac = super::rootcmds::kernel_cmds(PackageManager::Pacman, &[row("6.10.2-arch1-1", "")]);
    assert_eq!(pac[0].text, "sudo rm -r -- /usr/lib/modules/6.10.2-arch1-1");
    assert!(super::rootcmds::kernel_cmds(PackageManager::Unknown, &[row("1.2.3", "a")]).is_empty());
    let odd = super::rootcmds::kernel_cmds(PackageManager::Apt, &[row("1.2.3", "linux-image-1.2.3; rm -rf ~"), row("1.2.3", "-o=x"), row("1; x", "linux-image-1.2.3"), row("1.2.3", "")]);
    assert!(odd.is_empty(), "{odd:?}");
}

#[test]
fn the_finding_has_the_size_the_kernels_and_commands_for_the_owner_only() {
    let mut f = super::tests_group::empty_facts();
    f.kernels = Probe::ok("dpkg-query -W linux-image-*", vec![row("7.0.0-42-generic", "linux-image-7.0.0-42-generic"), row("7.0.0-38-generic", "linux-image-7.0.0-38-generic")]);
    let root = tempfile::tempdir().unwrap();
    let env = super::tests::test_env(root.path());
    let causes = super::group::group_causes(&f, &env);
    let c = causes.iter().find(|c| c.id == "disk:kernels").expect("a cause");
    assert_eq!((c.count, c.bytes), (2, 600 * 1024 * 1024));
    assert!(c.title.starts_with("2 old kernels") && c.summary.contains("never lists the running or the newest"), "{} / {}", c.title, c.summary);
    assert!(!c.has_no_root(), "KAgent runs nothing for it");
    assert!(matches!(&c.actions[0], Action::OwnerCommand { commands } if commands.len() == 2 && commands.iter().all(|k| k.root && k.text.starts_with("sudo apt-get remove --purge "))));
    f.kernels = Probe::ok("x", vec![]);
    assert!(!super::group::group_causes(&f, &env).iter().any(|c| c.id == "disk:kernels"), "nothing old, no finding");
    f.kernels = Probe::na("dpkg-query", "dpkg-query is not installed");
    assert!(super::group::unavailable(&f).iter().any(|u| u.area == "old kernels"));
}
