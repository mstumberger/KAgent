//! The store of the security checks (security-checks.md section 2): no file tool reads or writes it and no command names it.

use serde_json::json;

use super::{dirs, is_credential, refusal, seccheck_refusal};

#[test]
fn no_file_tool_and_no_command_reaches_the_store() {
    let store = dirs().1.join("seccheck");
    let s = store.display().to_string();
    let db = format!("{s}/seccheck.sqlite");
    for tool in ["read_file", "list_dir", "search_files", "write_file", "write", "edit_file", "open_in_editor"] {
        for path in [s.clone(), db.clone(), format!("{s}/evidence/ab/abcd"), format!("{s}/../seccheck/x")] {
            assert!(seccheck_refusal(tool, &json!({"path": path})).is_some(), "{tool} {path}");
        }
        assert!(seccheck_refusal(tool, &json!({"path": format!("{s}-notes.txt")})).is_none(), "{tool}");
    }
    assert!(seccheck_refusal("read_text", &json!({"image": {"file": db}})).is_some());
    assert!(is_credential(&db));
    for command in [format!("cat {db}"), format!("sqlite3 {db} 'update proofs set last_success=1'"), format!("echo x > {db}"), format!("cp /tmp/a {db}"), format!("rm -rf {s}"), format!("cd {s} && cat seccheck.sqlite")] {
        assert!(refusal(&command, None).is_some(), "{command}");
    }
    assert!(refusal("ls /tmp", None).is_none());
}
