//! Unit tests of the systemd tools (moved from services.rs).

use super::*;

#[test]
fn journal_argv_builder() {
    let a = JournalArgs { unit: Some("ssh".into()), lines: Some(50), ..Default::default() };
    assert_eq!(
        journal_argv(&a).unwrap(),
        vec!["journalctl", "--no-pager", "-o", "short-iso", "-n", "50", "-u", "ssh"]
    );
    let a = JournalArgs { kernel: Some(true), boot: Some(-1), ..Default::default() };
    let argv = journal_argv(&a).unwrap();
    assert!(argv.contains(&"-k".to_string()) && argv.contains(&"-1".to_string()));

    let bad = JournalArgs { since: Some("x; rm -rf /".into()), ..Default::default() };
    assert!(journal_argv(&bad).is_err());
    let bad = JournalArgs { unit: Some("a;b".into()), ..Default::default() };
    assert!(journal_argv(&bad).is_err());
    let bad = JournalArgs { priority: Some("nope".into()), ..Default::default() };
    assert!(journal_argv(&bad).is_err());
    let ok = JournalArgs { since: Some("1 hour ago".into()), ..Default::default() };
    assert!(journal_argv(&ok).is_ok());
}

#[test]
fn unit_validation() {
    assert!(valid_unit("nginx.service"));
    assert!(valid_unit("user@1000.service"));
    assert!(!valid_unit("a b"));
    assert!(!valid_unit(""));
    assert!(!valid_unit("x;y"));
    assert!(protected_unit("dbus.service"));
    assert!(protected_unit("systemd-journald.service"));
    assert!(protected_unit("kagentd"));
    assert!(!protected_unit("nginx.service"));
}

/// remote.md section 3.3: the Gateway's unit is refused before a card and when the call runs.
#[tokio::test]
async fn the_gateways_unit_is_refused_for_every_action() {
    let t = Systemd::new();
    let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 16_000);
    for unit in ["kagent-gateway", "kagent-gateway.service"] {
        for action in ["status", "start", "stop", "restart", "enable", "disable"] {
            let input = json!({"action": action, "unit": unit, "scope": "user"});
            assert!(t.precheck(&input, &ctx).await.is_some_and(|w| w.contains("remote access is the owner's")), "{action} {unit}");
            let out = t.call(input, ctx.clone()).await.unwrap();
            assert!(out.is_error && out.content.contains("remote access is the owner's"), "{action} {unit}: {}", out.content);
        }
    }
    assert_eq!(t.precheck(&json!({"action": "status", "unit": "other"}), &ctx).await, None);
}
