//! The client's pure parts: the arguments, the token's source, the exit codes.

use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::args::{parse, Cmd};
use super::exit;
use super::token::{from_file, TokenProblem};

fn p(args: &[&str]) -> Result<super::args::Parsed, String> {
    parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn the_commands_and_their_options() {
    assert_eq!(p(&["status"]).unwrap().cmd, Cmd::Status);
    assert_eq!(p(&["diagnose", "--area", "disk"]).unwrap().cmd, Cmd::Diagnose { area: "disk".into() });
    assert_eq!(p(&["diagnose"]).unwrap().cmd, Cmd::Diagnose { area: "all".into() });
    assert_eq!(p(&["call", "system_info", "--json", "{\"a\":1}"]).unwrap().cmd, Cmd::Call { tool: "system_info".into(), input: json!({"a": 1}) });
    assert_eq!(p(&["call", "system_info", "--input", "{\"a\":1}"]).unwrap().cmd, Cmd::Call { tool: "system_info".into(), input: json!({"a": 1}) });
    assert_eq!(p(&["call", "system_info"]).unwrap().cmd, Cmd::Call { tool: "system_info".into(), input: json!({}) });
    let out = p(&["--json", "status"]).unwrap();
    assert!(out.json && out.cmd == Cmd::Status, "a bare --json is the output switch");
    assert!(!p(&["status"]).unwrap().json);
    assert_eq!(p(&["changes", "--limit", "5"]).unwrap().cmd, Cmd::Changes { limit: 5 });
    assert_eq!(p(&["apply", "p_1", "--wait", "0"]).unwrap().cmd, Cmd::Apply { id: "p_1".into(), wait: 0 });
    assert_eq!(p(&["apply", "p_1"]).unwrap().cmd, Cmd::Apply { id: "p_1".into(), wait: 120 });
    assert_eq!(p(&["apply", "p_1", "--wait", "99999"]).unwrap().cmd, Cmd::Apply { id: "p_1".into(), wait: 900 });
    assert!(matches!(p(&["undo", "chg_1"]).unwrap().cmd, Cmd::Undo { .. }));
    assert_eq!(p(&["propose", "systemd", "--input", "{\"action\":\"restart\"}", "--reason", "it hangs"]).unwrap().cmd, Cmd::Propose { calls: vec![json!({"tool": "systemd", "input": {"action": "restart"}})], reason: "it hangs".into() });
    assert!(matches!(p(&["propose", "--calls", "[{\"tool\":\"a\",\"input\":{}}]", "--reason", "x"]).unwrap().cmd, Cmd::Propose { calls, .. } if calls.len() == 1));
    assert_eq!(p(&[]).unwrap().cmd, Cmd::Help);
    assert_eq!(p(&["--help"]).unwrap().cmd, Cmd::Help);
}

#[test]
fn a_bad_line_is_a_usage_error_and_there_is_no_option_for_a_token() {
    for bad in [&["nothing"][..], &["call"], &["propose", "systemd"], &["apply"], &["status", "extra"], &["diagnose", "--area"], &["call", "x", "--input", "not json"], &["status", "--token", "at_x"], &["apply", "p", "--wait", "soon"]] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
    assert!(!super::args::USAGE.contains("--token"), "the token is never an argument");
}

#[test]
fn a_token_file_that_others_can_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("token");
    let token = format!("at_{}", "ab".repeat(32));
    std::fs::write(&file, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(from_file(&file), Err(TokenProblem::Open(_, 0o100644))), "world readable");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert!(matches!(from_file(&file), Err(TokenProblem::Open(..))), "group readable");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(from_file(&file).unwrap(), token);
    assert_eq!(from_file(&dir.path().join("none")), Err(TokenProblem::Missing(dir.path().join("none"))));
    // Anything that is not an agent token is refused before it is sent anywhere: the owner's token has no `at_`.
    std::fs::write(&file, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef").unwrap();
    assert_eq!(from_file(&file), Err(TokenProblem::NotAnAgentToken));
    let shown = TokenProblem::Open(file.clone(), 0o100644).to_string();
    assert!(shown.contains("chmod 600"));
    assert!(TokenProblem::Missing(file).to_string().contains("Settings -> Agents"));
}

#[test]
fn the_answers_map_to_stable_exit_codes() {
    let ok = json!({"ok": true, "data": {"status": "ok"}});
    let err = |code: &str| json!({"ok": false, "error": {"code": code}});
    assert_eq!(exit::of_reply(200, &ok, false), exit::OK);
    assert_eq!(exit::of_reply(0, &json!({}), false), exit::UNREACHABLE, "no daemon");
    assert_eq!(exit::of_reply(401, &err("unauthorized"), false), exit::UNREACHABLE, "a revoked token");
    assert_eq!(exit::of_reply(403, &err("refused"), false), exit::REFUSED);
    assert_eq!(exit::of_reply(429, &err("rate_limited"), false), exit::REFUSED);
    assert_eq!(exit::of_reply(403, &err("needs_proposal"), false), exit::NEEDS_APPROVAL);
    assert_eq!(exit::of_reply(400, &err("invalid_input"), false), exit::USAGE);
    assert_eq!(exit::of_reply(404, &err("not_found"), false), exit::FAILED);
    let st = |s: &str, kind: &str| json!({"ok": true, "data": {"status": s, "kind": kind}});
    assert_eq!(exit::of_reply(200, &st("applied", "apply"), true), exit::OK);
    assert_eq!(exit::of_reply(200, &st("pending_approval", "proposal"), false), exit::OK, "propose made it");
    assert_eq!(exit::of_reply(200, &st("pending_approval", "apply"), true), exit::TIMED_OUT);
    assert_eq!(exit::of_reply(200, &st("pending_approval", "apply"), false), exit::NEEDS_APPROVAL);
    assert_eq!(exit::of_reply(200, &st("denied", "apply"), true), exit::DENIED);
    assert_eq!(exit::of_reply(200, &st("expired", "apply"), true), exit::TIMED_OUT);
    assert_eq!(exit::of_reply(200, &st("failed", "apply"), true), exit::FAILED);
    assert_eq!(exit::of_reply(200, &st("error", ""), false), exit::FAILED, "a tool that answered with an error");
    let codes = [exit::OK, exit::FAILED, exit::USAGE, exit::UNREACHABLE, exit::DENIED, exit::REFUSED, exit::TIMED_OUT, exit::NEEDS_APPROVAL];
    assert_eq!(codes.iter().collect::<std::collections::HashSet<_>>().len(), 8, "a distinct code each");
}
