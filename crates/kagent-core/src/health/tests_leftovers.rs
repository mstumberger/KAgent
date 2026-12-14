//! Flatpak and snap leftovers: parsers and collectors on the documented samples (`samples.rs`: from documentation,
//! not recorded) and a fake `Runner`; the findings and the commands shown for them.

use std::collections::HashMap;

use super::collect::*;
use super::leftovers::*;
use super::model::*;
use super::samples::*;
use super::tests::Fake;

const APPS_CMD: &str = "flatpak list --app --columns=application,runtime,installation";
const RT_CMD: &str = "flatpak list --runtime --columns=application,branch,size,installation";

fn flatpak_machine() -> Fake {
    Fake(HashMap::from([(APPS_CMD.to_string(), Ran::Out(FLATPAK_APPS.into())), (RT_CMD.to_string(), Ran::Out(FLATPAK_RUNTIMES.into()))]))
}

#[test]
fn flatpak_listings_parse() {
    let apps = parse_flatpak_apps(FLATPAK_APPS);
    assert_eq!(apps.len(), 3);
    assert_eq!(apps[0], ("org.freedesktop.Platform".to_string(), "24.08".to_string()));
    let rt = parse_flatpak_runtimes(FLATPAK_RUNTIMES);
    assert_eq!(rt.len(), 10);
    assert_eq!((rt[0].bytes, rt[0].installation.as_str()), (604_500_000, "system"));
    assert_eq!(rt[9].bytes, 512, "`512 bytes` is 512");
    assert!(parse_flatpak_runtimes("Application ID\tBranch\tSize\tInstallation\n").is_empty(), "a header is no runtime");
    assert!(parse_flatpak_apps("").is_empty() && parse_flatpak_runtimes("").is_empty());
    assert_eq!(parse_flatpak_runtimes("org.a.B\t1\t1.2\u{a0}GB\tuser\n")[0].bytes, 1_200_000_000, "GLib's no-break space");
}

#[tokio::test]
async fn unused_runtimes_are_found_with_a_count_and_a_size() {
    let p = collect_flatpak(&flatpak_machine()).await;
    let rows = p.get().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["org.freedesktop.Platform//22.08", "org.freedesktop.Platform.GL.default//22.08", "org.freedesktop.Platform.Locale//22.08", "org.gnome.Platform//45", "org.kde.Platform//5.15-23.08"]);
    assert_eq!(rows.iter().filter(|r| r.detail == "system").map(|r| r.bytes).sum::<u64>(), 1_792_400_000);
    assert_eq!(rows[4].detail, "user");
    assert!(!names.iter().any(|n| n.contains("Gtk3theme")), "a theme is never a candidate");
    assert!(!names.contains(&"org.freedesktop.Platform.GL.default//24.08"), "an extension of a used runtime is used");
}

#[tokio::test]
async fn no_flatpak_or_snap_is_not_available_never_a_finding() {
    let none = Fake(HashMap::new());
    let f = collect_flatpak(&none).await;
    assert!(f.value.is_none());
    assert_eq!(f.unavailable.as_deref(), Some("flatpak is not installed"));
    let s = collect_snap(&none, std::path::Path::new("/nonexistent")).await;
    assert!(s.value.is_none());
    assert_eq!(s.unavailable.as_deref(), Some("snap is not installed"));
    let failed = Fake(HashMap::from([("snap list --all".to_string(), Ran::Failed { code: Some(1), text: "error: cannot communicate with server".into() })]));
    assert!(collect_snap(&failed, std::path::Path::new("/x")).await.unavailable.unwrap().starts_with("the command failed"));
    let empty = Fake(HashMap::from([(APPS_CMD.to_string(), Ran::Out(String::new())), (RT_CMD.to_string(), Ran::Out(String::new()))]));
    assert!(collect_flatpak(&empty).await.get().unwrap().is_empty(), "nothing installed is an empty answer");
}

#[tokio::test]
async fn disabled_snap_revisions_are_summed_from_their_files() {
    assert_eq!(parse_snap_disabled(SNAP_LIST_ALL), [("core22".to_string(), "1122".to_string()), ("firefox".to_string(), "4336".to_string())]);
    assert!(parse_snap_disabled("No snaps are installed yet.\n").is_empty());
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("core22_1122.snap"), vec![0u8; 70_000]).unwrap();
    std::fs::write(d.path().join("firefox_4336.snap"), vec![0u8; 250_000]).unwrap();
    std::fs::write(d.path().join("firefox_4379.snap"), vec![0u8; 999_999]).unwrap();
    let m = Fake(HashMap::from([("snap list --all".to_string(), Ran::Out(SNAP_LIST_ALL.into()))]));
    let rows = collect_snap(&m, d.path()).await.value.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().map(|r| r.bytes).sum::<u64>(), 320_000, "the current revisions are not counted");
    let missing = collect_snap(&m, std::path::Path::new("/nonexistent-snaps")).await.value.unwrap();
    assert_eq!(missing.iter().map(|r| r.bytes).sum::<u64>(), 0, "an unreadable file is 0, not an error");
}

fn facts_with(flatpak: Probe<Vec<Leftover>>, snap: Probe<Vec<Leftover>>) -> Facts {
    Facts { flatpak, snap, ..super::tests_group::empty_facts() }
}

#[tokio::test]
async fn the_findings_carry_size_count_and_commands_that_are_shown_not_run() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("core22_1122.snap"), vec![0u8; 70_000_000]).unwrap();
    let snap = Fake(HashMap::from([("snap list --all".to_string(), Ran::Out(SNAP_LIST_ALL.into()))]));
    let f = facts_with(collect_flatpak(&flatpak_machine()).await, collect_snap(&snap, d.path()).await);
    let env = super::tests::test_env(d.path());
    let causes = super::group::group_causes(&f, &env);
    let fp = causes.iter().find(|c| c.id == "disk:flatpak").unwrap();
    assert_eq!((fp.count, fp.bytes), (5, 1_792_400_512));
    assert!(fp.title.contains("1.8 GB") && fp.confidence == Confidence::High);
    assert_eq!(fp.evidence[0].command, "flatpak list --runtime");
    let sn = causes.iter().find(|c| c.id == "disk:snap").unwrap();
    assert_eq!((sn.count, sn.bytes), (2, 70_000_000));
    for c in [fp, sn] {
        assert_eq!(c.actions.len(), 1);
        let Action::OwnerCommand { commands } = &c.actions[0] else { panic!("only commands for the owner: {:?}", c.actions) };
        assert!(!commands.is_empty());
    }
    let Action::OwnerCommand { commands } = &sn.actions[0] else { unreachable!() };
    assert_eq!(commands.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["sudo snap remove core22 --revision 1122", "sudo snap remove firefox --revision 4336"]);
    // no fix of them exists
    let out = super::fix::plan_fix("disk:snap", &f, &env, &[]);
    assert!(out.is_err(), "nothing is removed by a fix");
    assert!(super::fix::plan_fix("disk:flatpak", &f, &env, &[]).is_err());
}

#[test]
fn nothing_found_or_not_installed_makes_no_finding() {
    let env = super::tests::test_env(std::path::Path::new("/x"));
    let f = facts_with(Probe::ok("flatpak list --runtime", vec![]), Probe::na("snap list --all", "snap is not installed"));
    assert!(super::group::group_causes(&f, &env).is_empty());
    let u = super::group::unavailable(&f);
    assert!(u.iter().any(|u| u.area == "snap" && u.reason == "snap is not installed"));
}
