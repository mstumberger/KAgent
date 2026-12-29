use super::*;

fn result(code: i32, stdout: &str, stderr: &str) -> super::super::exec::ExecResult {
    super::super::exec::ExecResult { code: Some(code), stdout: stdout.into(), stderr: stderr.into(), ..Default::default() }
}

/// v0.0.2 section 7: exit 2 is an error of the search, not "no matches".
#[test]
fn a_bare_tilde_and_a_tilde_path_are_the_home_folder() {
    let home = std::env::var("HOME").unwrap();
    assert_eq!(std::path::Path::new(&expand("~")), std::path::Path::new(&home), "the default path of search_files");
    assert_eq!(expand("~/x"), format!("{}/x", home.trim_end_matches('/')));
    assert_eq!(expand("~user/x"), "~user/x");
    assert_eq!(expand("/etc"), "/etc");
}

#[test]
fn search_exit_codes() {
    let none = search_output("x", "/h", &result(1, "", ""), 100);
    assert!(none.is_error && none.content == "no matches for /x/ in /h", "{}", none.content);
    let denied = "rg: /h/.cache/priv: Permission denied (os error 13)";
    let failed = search_output("x", "/h", &result(2, "", denied), 100);
    assert!(failed.is_error && failed.content.contains("failed (exit 2: rg: /h/.cache/priv: Permission denied") && failed.content.contains("not \"no matches\""), "{}", failed.content);
    let partial = search_output("x", "/h", &result(2, "/h/a:1:x\n", &format!("{denied}\n{denied}\n{denied}\n{denied}")), 100);
    assert!(!partial.is_error && partial.content.starts_with("1 matches for /x/ in /h\n/h/a:1:x\n"), "{}", partial.content);
    assert!(partial.content.contains("did not finish cleanly (exit 2: ") && partial.content.contains("(and 1 more)"), "{}", partial.content);
    // agent-loop.md B.2 question 4: a result cut at max_results says how many there are and how to get the rest.
    let ok = search_output("x", "/h", &result(0, "/h/a:1:x\n/h/b:2:x\n", ""), 1);
    assert_eq!(
        (ok.is_error, ok.content.as_str()),
        (false, "2 matches for /x/ in /h (first 1 shown)\n/h/a:1:x\n... 1 more not shown (narrow the pattern or the path, or raise max_results)\n"),
        "max_results"
    );
    let all = search_output("x", "/h", &result(0, "/h/a:1:x\n/h/b:2:x\n", ""), 2);
    assert_eq!(all.content, "2 matches for /x/ in /h\n/h/a:1:x\n/h/b:2:x\n", "nothing cut, no note");
}

#[tokio::test]
async fn read_file_refuses_a_credential_file() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("token");
    std::fs::write(&secret, "not-a-real-token\n").unwrap();
    let other = dir.path().join("notes.txt");
    std::fs::write(&other, "hello\n").unwrap();
    let tool = ReadFile::with_credential_check(Arc::new(|p: &str| p.ends_with("/token")));
    let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 4_000);
    let out = tool.call(json!({"path": secret.display().to_string()}), ctx.clone()).await.unwrap();
    assert!(out.is_error && out.content.contains("refused"), "{}", out.content);
    assert!(!out.content.contains("not-a-real-token"), "the content must not leak");
    let out = tool.call(json!({"path": other.display().to_string()}), ctx).await.unwrap();
    assert!(!out.is_error && out.content.contains("hello"), "{}", out.content);
}

#[test]
fn search_rows_from_a_credential_file_are_recognised() {
    let (config, _) = crate::agent::hooks::protect::dirs();
    let token = config.join("token").display().to_string();
    assert!(credential_line(&format!("{token}:1:abc")));
    assert!(!credential_line("/etc/hostname:1:box"));
    assert!(!credential_line(&format!("{}/skills/x/SKILL.md:1:token", config.display())));
}

/// routes.md 12.12.4: a search from above runs and shows nothing of the exports, whatever glob the model gives.
#[tokio::test]
async fn a_search_from_above_leaves_the_exports_out() {
    let dir = tempfile::tempdir().unwrap();
    let exports = dir.path().join("Documents/KAgent/runs");
    std::fs::create_dir_all(&exports).unwrap();
    std::fs::create_dir_all(dir.path().join("src/runs")).unwrap();
    std::fs::write(exports.join("run_x.txt"), "needle in the export\n").unwrap();
    std::fs::write(dir.path().join("src/runs/a.txt"), "needle in the project\n").unwrap();
    let tool = SearchFiles::leaving_out(&exports);
    let ctx = ToolContext::standalone(std::time::Duration::from_secs(20), 4_000);
    for glob in [None, Some("*.txt")] {
        let mut input = json!({"pattern": "needle", "path": dir.path().display().to_string()});
        if let Some(glob) = glob {
            input["glob"] = json!(glob);
        }
        let out = tool.call(input, ctx.clone()).await.unwrap();
        assert!(!out.is_error && out.content.contains("needle in the project") && !out.content.contains("in the export"), "{}", out.content);
    }
}

#[tokio::test]
async fn a_search_names_its_rows_by_the_real_path_and_drops_the_cut_row() {
    let dir = tempfile::tempdir().unwrap();
    let top = std::fs::canonicalize(dir.path()).unwrap().display().to_string();
    for n in 0..40 {
        std::fs::write(dir.path().join(format!("file-{n}.txt")), format!("needle {}\n", "x".repeat(37))).unwrap();
    }
    let tool = SearchFiles::new();
    let rows = |out: &str| out.lines().skip(1).filter(|l| l.contains("xxx")).map(String::from).collect::<Vec<_>>();
    let ctx = ToolContext::standalone(std::time::Duration::from_secs(20), 100_000);
    let all = tool.call(json!({"pattern": "needle", "path": format!("{top}//")}), ctx).await.unwrap();
    assert!(!rows(&all.content).is_empty() && rows(&all.content).iter().all(|l| l.starts_with(&format!("{top}/file-"))), "{}", all.content);
    // 4 times the cap is what is kept of the output.
    let ctx = ToolContext::standalone(std::time::Duration::from_secs(20), 250);
    let cut = tool.call(json!({"pattern": "needle", "path": top}), ctx).await.unwrap();
    assert!(!rows(&cut.content).is_empty() && rows(&cut.content).iter().all(|l| l.starts_with(&format!("{top}/file-"))), "{}", cut.content);
}
