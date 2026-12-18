use super::*;

#[test]
fn the_setting_is_off_by_default_and_its_list_is_never_emptied() {
    let p = PushPolicy::default();
    assert!(!p.enabled);
    assert_eq!(p.prefix, "kagent/");
    assert!(p.validate().is_ok());
    // The owner's list adds; the built-in ones always stay.
    let p: PushPolicy = serde_json::from_value(serde_json::json!({"protected": []})).unwrap();
    assert_eq!(p.patterns(), ["main", "master", "develop", "release/*", "trunk"]);
    let p: PushPolicy = serde_json::from_value(serde_json::json!({"protected": ["prod", "hotfix/*"]})).unwrap();
    assert_eq!(p.patterns().len(), 7);
    assert!(serde_json::from_value::<PushPolicy>(serde_json::json!({"enable": true})).is_err(), "an unknown key fails");
    for prefix in ["", "kagent", "-x/", "refs/heads/", "a..b/", "a b/", "k\u{202e}/", &"x".repeat(41)] {
        let bad = PushPolicy { prefix: prefix.to_string(), ..Default::default() };
        assert!(bad.validate().unwrap_err().starts_with("push.prefix"), "{prefix:?}");
    }
    let bad = PushPolicy { protected: vec!["ok".into(), "a..b".into()], ..Default::default() };
    assert!(bad.validate().unwrap_err().starts_with("push.protected[1]"));
    let many = PushPolicy { protected: (0..21).map(|i| format!("b{i}")).collect(), ..Default::default() };
    assert!(many.validate().is_err());
}

#[test]
fn hostile_branch_names_are_refused() {
    for name in ["-x", "a..b", "refs/tags/x", "refs/heads/main", "a:b", "HEAD", "a b", "a\nb", "a\u{7f}", "a\u{202e}b", "a\u{200b}b", "x/.hidden", "x.lock", "x/", "/x", "a//b", "a@{1}", "a~1", "a^", "a?", "a*", "a[", "a\\b", "x.", ""] {
        assert!(ref_problem(name, false).is_some(), "{name:?}");
    }
    assert!(ref_problem("kagent/run_0a1b2c3d/t1", false).is_none());
    assert!(ref_problem("release/*", true).is_none() && ref_problem("release/*", false).is_some());
}

#[test]
fn the_destination_is_made_from_ids_only() {
    assert_eq!(destination("kagent/", "run_0a1b2c3d", 2).unwrap(), "kagent/run_0a1b2c3d/t2");
    for run in ["run_../x", "-run", "run_a b", "main", "run_", "run_x\u{202e}"] {
        assert!(destination("kagent/", run, 1).is_err(), "{run}");
    }
    assert!(destination("kagent/", "run_0a1b2c3d", 0).is_err());
}

#[test]
fn main_master_the_default_and_protected_patterns_are_refused() {
    let p = PushPolicy { protected: vec!["prod".into(), "kagent/run_bad*/*".into()], ..Default::default() };
    for b in ["main", "master", "develop", "trunk", "release/1.0", "prod"] {
        assert!(protected_problem(&p, b, None).is_some(), "{b}");
    }
    assert!(protected_problem(&p, "kagent/run_0a1b2c3d/t1", Some("kagent/run_0a1b2c3d/t1")).unwrap().contains("default branch"));
    assert!(protected_problem(&p, "kagent/run_badbad00/t1", None).is_some(), "an owner's pattern");
    assert!(protected_problem(&p, "kagent/run_0a1b2c3d/t1", Some("main")).is_none());
    // `*` stays within one part of the name.
    assert!(!matches("release/*", "release/a/b") && matches("release/*", "release/") && !matches("main", "mainline"));
}

#[test]
fn a_remote_is_a_name_never_a_url_or_an_option() {
    for name in ["--receive-pack=evil", "-o", "https://evil.example/x", "/tmp/repo", "../x", ".hidden", "a b", "a\u{202e}", "", "git@host:x", "file:///x", "a..b"] {
        assert!(remote_problem(name).is_some(), "{name:?}");
    }
    for name in ["origin", "upstream", "my-fork", "fork_2.x"] {
        assert!(remote_problem(name).is_none(), "{name}");
    }
}

#[test]
fn only_https_and_ssh_urls_without_credentials() {
    let ok = check_url("https://github.com/owner/repo.git").unwrap();
    assert_eq!((ok.scheme, ok.shown().as_str()), ("https", "github.com/owner/repo.git"));
    assert_eq!(check_url("git@github.com:owner/repo.git").unwrap().shown(), "github.com/owner/repo.git");
    assert_eq!(check_url("ssh://git@host.example:2222/x/y.git").unwrap().shown(), "host.example:2222/x/y.git");
    for url in ["http://h/x", "git://h/x", "file:///tmp/x", "ext::sh -c evil", "fake::https://h/x", "/tmp/bare.git", "./x", "~/x", "../x", "-uevil:x", "host", "https://h/", "https://h/a/../b", "https://h/x\u{1b}[31m", "https://h/x y", "ssh://-oProxyCommand=touch@h/r.git", "ssh://@h/r.git", "ssh://a;b@h/r.git", "a$b@h:r.git", "@h:r.git"] {
        assert!(check_url(url).is_err(), "{url}");
    }
    for url in ["https://user:hunter2@h.example/x.git", "https://token@h.example/x.git", "ssh://user:hunter2@h.example/x.git", "user:hunter2@h.example:x"] {
        let e = check_url(url).unwrap_err();
        assert!(!e.contains("hunter2") && !e.contains("token@") && !e.contains("user"), "never echoed: {e}");
    }
}
