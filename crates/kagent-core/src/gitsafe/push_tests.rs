use std::path::Path;

use super::*;

const A: &str = "0123456789abcdef0123456789abcdef01234567";
const B: &str = "89abcdef0123456789abcdef0123456789abcdef";

const URL: &str = "https://github.com/o/r.git";

fn call(url: &str, sha: &str, branch: &str, expected: Option<&str>) -> PushCall {
    PushCall { url: url.into(), sha: sha.into(), branch: branch.into(), expected: expected.map(str::to_string) }
}

#[test]
fn the_one_push_has_exactly_this_form() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().to_string();
    let v = argv(dir.path(), &call(URL, A, "kagent/run_0a1b2c3d/t1", Some(B)), None).unwrap();
    let mut want: Vec<String> = vec!["git".into(), "-C".into(), d];
    want.extend(super::super::FLAGS.iter().map(|s| s.to_string()));
    want.extend(PUSH_PRE.iter().map(|s| s.to_string()));
    want.extend(["push", "--porcelain", "--no-verify", "--atomic", &format!("--force-with-lease=refs/heads/kagent/run_0a1b2c3d/t1:{B}"), URL, &format!("{A}:refs/heads/kagent/run_0a1b2c3d/t1")].iter().map(|s| s.to_string()));
    assert_eq!(v, want);
    // The first push: the lease says the branch must not exist.
    let first = args(&call(URL, A, "kagent/run_0a1b2c3d/t1", None), false).unwrap();
    assert_eq!(first[3], "--force-with-lease=refs/heads/kagent/run_0a1b2c3d/t1:");
    // Every other call keeps the transport off; this one allows https and ssh only, after it.
    let at = |s: &str| v.iter().position(|a| a == s).unwrap();
    assert!(at("protocol.allow=never") < at("protocol.https.allow=always") && at("protocol.ssh.allow=always") < at("push"));
    assert!(!v.iter().any(|a| a.contains("protocol.file") || a.contains("protocol.ext") || a == "--force" || a == "-f" || a.starts_with('+') || a.contains("--mirror") || a.contains("--tags") || a.contains("--all") || a.contains("--delete") || a.contains("--follow-tags")), "{v:?}");
}

#[test]
fn hostile_parts_never_reach_the_argv() {
    let b = "kagent/run_0a1b2c3d/t1";
    let bad = [
        call("--receive-pack=evil", A, b, None),
        call("-o", A, b, None),
        call("origin", A, b, None),
        call("https://user:pw@evil.example/x.git", A, b, None),
        call("ssh://-oProxyCommand=x@h/r.git", A, b, None),
        call("-oProxyCommand=x@h:r.git", A, b, None),
        call("ext::sh -c x", A, b, None),
        call("/tmp/repo", A, b, None),
        call(URL, "HEAD", b, None),
        call(URL, &A[..12], b, None),
        call(URL, &format!("+{}", &A[1..]), b, None),
        call(URL, A, b, Some("main")),
        call(URL, A, "refs/tags/x", None),
        call(URL, A, "-x", None),
        call(URL, A, "a..b", None),
        call(URL, A, "a:b", None),
        call(URL, A, "a\u{202e}b", None),
        call(URL, A, "a\nb", None),
        call(URL, A, "HEAD", None),
    ];
    for c in bad {
        assert!(args(&c, false).is_err(), "{c:?}");
    }
    // A test's bare repository is a path only with the seam's file switch.
    assert!(args(&call("/tmp/repo", A, b, None), true).is_ok());
}

#[test]
fn the_hardened_way_refuses_every_transport_but_this_one() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["push", "fetch", "pull", "clone", "ls-remote", "archive", "submodule", "bundle", "send-pack", "fetch-pack", "http-push", "remote-ext", "remote-fd", "upload-pack", "receive-pack", "request-pull"] {
        assert!(super::super::argv(dir.path(), &[], sub, &["origin"]).unwrap_err().contains("transport"), "{sub}");
        assert!(super::super::command(dir.path(), sub, &[]).is_err(), "{sub}");
    }
    assert!(super::super::argv(dir.path(), &[], "remote", &["update"]).is_err());
    assert!(super::super::argv(dir.path(), &[], "remote", &["get-url", "--push", "origin"]).is_ok());
}

#[test]
fn a_remotes_words_are_cleaned_and_cut() {
    assert_eq!(clean("a\u{1b}[31mred\u{1b}[0m b\u{1b}]0;title\u{7} c\u{1b}]8;;https://x\u{1b}\\link\u{1b}]8;;\u{1b}\\ \u{202e}d\u{200b}e\r", 200), "ared b clink de");
    assert_eq!(clean(&"x".repeat(500), 200).len(), 200);
    let out = parse("To /secret/path\n!\tabc:refs/heads/k/t1\t[rejected] (stale info)\nDone\n", "remote: \u{1b}[2Jhi\nerror: failed", false, "k/t1");
    assert_eq!((out.done, out.flag, out.summary.as_str()), (false, Some('!'), "[rejected] (stale info)"));
    assert_eq!(out.lines, ["remote: hi", "error: failed"]);
    let ok = parse("*\tabc:refs/heads/k/t1\t[new branch]\n", "", true, "k/t1");
    assert!(ok.done);
    // A line for another ref decides nothing.
    assert!(!parse("*\tabc:refs/heads/other\t[new branch]\n", "", true, "k/t1").done);
}

#[test]
fn the_seam_of_the_tests_is_the_only_way_to_the_file_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let c = call(URL, A, "kagent/run_0a1b2c3d/t1", None);
    assert!(!argv(dir.path(), &c, None).unwrap().iter().any(|a| a.contains("protocol.file")));
    let seam = Seam { home: dir.path().to_path_buf(), allow_file: true };
    assert!(argv(dir.path(), &c, Some(&seam)).unwrap().iter().any(|a| a == "protocol.file.allow=always"));
    // In the daemon's build `Seam` has no value at all (an empty enum): the source says so.
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gitsafe/push.rs")).unwrap();
    assert!(text.contains("#[cfg(not(test))]\n#[derive(Debug, Clone)]\npub enum Seam {}"));
}

/// The source walk: the transport's words appear in this file only, and `push` reaches git only here.
#[test]
fn no_other_source_starts_a_transport() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut files = Vec::new();
    super::super::tests::walk(&root.join("crates"), &mut files);
    assert!(files.len() > 200);
    let words = ["protocol.https.allow", "protocol.ssh.allow", "--force-with-lease=", "bare_command(", "argv_any("];
    let mut found: Vec<(String, &str)> = Vec::new();
    for p in &files {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().to_string();
        if super::super::tests::is_test_file(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(p).unwrap_or_default();
        for w in words {
            if text.contains(w) {
                found.push((rel.clone(), w));
            }
        }
    }
    let allowed = |f: &str, w: &str| f == "crates/kagent-core/src/gitsafe/push.rs" || (f == "crates/kagent-core/src/gitsafe.rs" && matches!(w, "bare_command(" | "argv_any("));
    let other: Vec<_> = found.iter().filter(|(f, w)| !allowed(f, w)).collect();
    assert!(other.is_empty(), "a transport outside gitsafe::push: {other:?}");
}

/// Security review, nit: git's traces would write the transport (and an https credential header) somewhere; the push removes them.
#[test]
fn the_push_removes_gits_traces_and_the_askpass_programs() {
    let got = removed_env(["GIT_TRACE".to_string(), "GIT_TRACE2_EVENT".into(), "GIT_TRACE_SETUP".into(), "PATH".into(), "HOME".into()].into_iter());
    for k in ["GIT_ASKPASS", "SSH_ASKPASS", "GIT_CURL_VERBOSE", "GIT_TRACE_CURL", "GIT_TRACE_PACKET", "GIT_TRACE", "GIT_TRACE2_EVENT", "GIT_TRACE_SETUP"] {
        assert!(got.contains(&k.to_string()), "{k}");
    }
    assert!(!got.iter().any(|k| k == "PATH" || k == "HOME"));
}
