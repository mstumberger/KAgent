//! Targets and host names (security-checks.md section 14).

use super::settings::Kind;
use super::test_rig::rig;
use super::{host, targets};

#[test]
fn a_trailing_dot_upper_case_and_punycode_give_the_same_target() {
    for raw in ["Example.ORG", "example.org.", "  example.org  "] {
        assert_eq!(host::site(raw).unwrap(), "example.org", "{raw}");
    }
    assert_eq!(host::site("BÜCHER.example").unwrap(), host::site("xn--bcher-kva.example").unwrap());
    let r = rig();
    r.site("example.org");
    assert_eq!(r.sec.add_target(Kind::Site, "EXAMPLE.org.", None).unwrap_err().code, "duplicate");
}

#[test]
fn a_port_a_scheme_a_path_a_user_and_an_address_are_not_host_names() {
    for raw in ["example.org:443", "https://example.org", "example.org/x", "a@example.org", "example.org?x", "1.2.3.4", "[::1]", "::1", "127.1", "2130706433", "0x7f.0.0.1", "localhost", "intranet", "printer.local", "x.internal", "a b.org", "a..org", "%61.org", ""] {
        assert!(host::site(raw).is_err(), "{raw}");
    }
}

#[test]
fn a_name_that_only_contains_the_target_is_not_the_target() {
    let r = rig();
    let (t, _) = r.site("example.org");
    for other in ["example.org.evil.test", "notexample.org", "www.example.org"] {
        assert_ne!(host::site(other).unwrap(), t.value);
        assert_eq!(r.sec.target(other).unwrap_err().code, "not_found", "{other}");
    }
}

#[test]
fn an_unknown_id_and_a_free_address_are_not_targets() {
    let r = rig();
    r.site("example.org");
    for id in ["t_00000000", "example.org", "https://example.org", "/etc", ""] {
        assert_eq!(r.sec.target(id).unwrap_err().code, "not_found", "{id}");
    }
}

#[test]
fn a_repository_is_a_folder_inside_the_home_with_git() {
    let r = rig();
    let outside = r.dir.path().join("outside");
    std::fs::create_dir_all(outside.join(".git")).unwrap();
    std::fs::create_dir_all(r.home.join("plain")).unwrap();
    std::fs::create_dir_all(r.home.join(".git")).unwrap();
    std::os::unix::fs::symlink(&outside, r.home.join("leads-out")).unwrap();
    std::fs::create_dir_all(r.home.join("linked")).unwrap();
    std::os::unix::fs::symlink(outside.join(".git"), r.home.join("linked/.git")).unwrap();
    for bad in [outside.clone(), r.home.clone(), r.home.join("leads-out"), r.home.join("plain"), r.home.join("linked"), r.home.join("gone")] {
        assert!(targets::repo_folder(bad.to_str().unwrap(), &r.home).is_err(), "{}", bad.display());
        assert_eq!(r.sec.add_target(Kind::Repo, bad.to_str().unwrap(), None).unwrap_err().code, "bad_target");
    }
    r.folder_with_git("work");
    let t = r.sec.add_target(Kind::Repo, "~/work", Some("Work")).unwrap();
    assert_eq!(t.value, std::fs::canonicalize(r.home.join("work")).unwrap().to_str().unwrap(), "stored as its real path");
    assert_eq!(r.sec.store.proof(&t).unwrap().how.as_deref(), Some("registered"), "proven by the registration");
}

#[test]
fn the_51st_target_and_an_alias_that_is_a_flag_are_refused() {
    let r = rig();
    for alias in ["-oProxyCommand=x", "-l", "a b", "a;b", ""] {
        assert_eq!(r.sec.add_target(Kind::Server, alias, None).unwrap_err().code, "bad_target", "{alias}");
    }
    for i in 0..50 {
        r.sec.add_target(Kind::Server, &format!("host{i}"), None).unwrap();
    }
    assert_eq!(r.sec.add_target(Kind::Server, "one-more", None).unwrap_err().code, "too_many");
}

#[test]
fn a_section_that_cannot_be_read_counts_as_off_and_is_not_overwritten() {
    let r = rig();
    let broken = serde_json::json!({"enabled": true, "targets": [], "extraThing": 1});
    r.settings.write().unwrap().extra.insert("seccheck".into(), broken.clone());
    assert!(!r.sec.config().enabled, "off");
    assert_eq!(r.sec.add_target(Kind::Server, "web1", None).unwrap_err().code, "unreadable");
    assert_eq!(r.settings.read().unwrap().extra["seccheck"], broken, "kept as it was");
}

#[test]
fn a_target_written_into_the_settings_by_hand_is_unproven() {
    let r = rig();
    r.folder_with_git("work");
    let value = std::fs::canonicalize(r.home.join("work")).unwrap().to_string_lossy().to_string();
    let forged = super::settings::Target { id: "t_0badf00d".into(), kind: Kind::Repo, value, label: "x".into(), added_at: "2026-01-01T00:00:00Z".into(), cloud_code: false };
    assert_eq!(r.sec.store.proof(&forged).unwrap().last_success, None);
}

#[test]
fn removing_a_target_takes_its_proof_with_it() {
    let r = rig();
    let (t, _) = r.site("example.org");
    r.sec.remove_target(&t.id).unwrap();
    assert!(r.sec.store.proof(&t).unwrap().token.is_empty() && r.sec.config().targets.is_empty());
    assert_eq!(r.sec.remove_target(&t.id).unwrap_err().code, "not_found");
}
