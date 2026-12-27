//! Matching (allow-list.md section 3): bypass attempts by the text, every class again at match time (an entry written
//! into the file by hand), the program as stored and resolved, path patterns, the count. Nothing runs.

use super::*;

fn lit(v: &str) -> Pattern {
    Pattern::Literal { value: v.into() }
}

fn real(p: &str) -> String {
    std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()
}

/// An entry as it would sit in the file, without the checks of `check_entry` (a hand-edited file).
fn hand(id: &str, program: &str, args: Vec<Pattern>, rest: Option<Rest>) -> Entry {
    Entry { id: id.into(), program: program.into(), args, rest, note: String::new(), source: Source::Owner, added_at: String::new(), uses: 0, last_used: None }
}

fn ls_la() -> Vec<Entry> {
    vec![hand("al_ls", &real("/usr/bin/ls"), vec![lit("-la")], None)]
}

#[test]
fn the_exact_command_matches_and_runs_the_stored_program() {
    let m = match_command(&ls_la(), "ls -la", None).unwrap();
    assert_eq!(m, Matched { id: "al_ls".into(), argv: vec![real("/usr/bin/ls"), "-la".into()] });
    // Quotes are read as bash reads them; the absolute path names the same file.
    assert_eq!(match_command(&ls_la(), "ls '-la'", None).unwrap().argv[1], "-la");
    assert!(match_command(&ls_la(), "/usr/bin/ls -la", None).is_ok());
    assert!(match_command(&[], "ls -la", None).is_err(), "an empty list matches nothing");
}

#[test]
fn operators_substitutions_redirects_globs_and_more_never_match() {
    for cmd in [
        "ls -la; rm -rf x", "ls -la && id", "ls -la || id", "ls -la | sh", "ls -la &", "ls -la > /tmp/x", "ls -la >> f", "ls -la < f",
        "ls -la 2>/dev/null", "ls -la $(id)", "ls -la `id`", "ls -la $HOME", "ls -la ${X}", "ls -la *", "ls -la ?", "ls -la [ab]",
        "ls -la {a,b}", "ls -la ~", "ls -la # c", "ls\\ -la", "ls -l\\a", "ls -la\nid", "ls -la\rid", "(ls -la)", "{ ls -la; }",
        "A=1 ls -la", "env ls -la", "nice ls -la", "timeout 5 ls -la", "command ls -la", "exec ls -la", "eval ls -la",
        "ls -la\u{202e}", "ls\u{200b} -la", "ls \"-la", "ls -la <(id)", "ls -la >(id)", "ls -la <<< x", "ls -la extra", "ls",
        "ls -la -la", "ls '*' -la", "sudo ls -la", "ls -la \"$(id)\"",
    ] {
        assert!(match_command(&ls_la(), cmd, None).is_err(), "must not match: {cmd:?}");
    }
}

#[test]
fn every_class_is_refused_again_at_match_time() {
    let name = || Some(Rest { pattern: Pattern::Name {}, max: 4 });
    let mut entries = vec![];
    for p in ["/usr/bin/bash", "/usr/bin/sh", "/usr/bin/sudo", "/usr/bin/env", "/usr/bin/python3", "/usr/bin/rm", "/usr/bin/find", "/usr/bin/kill", "/usr/bin/xargs"] {
        if let Ok(r) = std::fs::canonicalize(p) {
            entries.push(hand(p, &r.to_string_lossy(), vec![], name()));
            entries.push(hand(p, &r.to_string_lossy(), vec![lit("-c")], name()));
        }
    }
    if let Ok(rm) = std::fs::canonicalize("/usr/bin/rm") {
        assert!(match_command(&entries, &format!("{} foo", rm.display()), None).is_err(), "rm by its real file's name");
    }
    for cmd in ["bash -c id", "sh -c id", "sudo id", "env id", "python3 -c x", "rm foo", "find foo -exec", "find foo -delete", "kill 1", "xargs id"] {
        assert!(match_command(&entries, cmd, None).is_err(), "{cmd}");
    }
    // Class G: KAgent's own files, credentials and API, as a word of the command and as the working folder.
    let (config, _) = crate::agent::hooks::protect::dirs();
    let cat = vec![hand("cat", &real("/usr/bin/cat"), vec![], Some(Rest { pattern: Pattern::Path { under: "/home".into() }, max: 1 })), hand("cat-name", &real("/usr/bin/cat"), vec![Pattern::Name {}], None)];
    let token = config.join("token");
    assert!(match_command(&cat, &format!("cat {}", token.display()), None).is_err());
    assert!(match_command(&cat, "cat token", Some(&config.to_string_lossy())).is_err(), "a relative name in KAgent's config folder");
    let home = std::env::var("HOME").unwrap();
    assert!(match_command(&cat, &format!("cat {home}/.ssh/id_ed25519"), None).is_err());
    // The port as an address on this machine; the digits alone are a file's name (token-guard.md section 2).
    let curl = vec![hand("curl", "/usr/bin/curl", vec![lit("localhost:7878")], None)];
    let why = match_command(&curl, "curl localhost:7878", None).map(|_| ()).unwrap_err();
    assert!(why.contains("KAgent's API"), "{why}");
}

#[test]
fn path_patterns_resolve_and_stay_inside() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let inside = root.join("in");
    let outside = root.join("out");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret"), "s").unwrap();
    std::fs::write(inside.join("ok.txt"), "o").unwrap();
    std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
    std::os::unix::fs::symlink(outside.join("nothing-yet"), inside.join("dangling")).unwrap();
    let e = vec![hand("p", &real("/usr/bin/cat"), vec![Pattern::Path { under: inside.to_string_lossy().to_string() }], None)];
    let i = inside.display();
    let ok = match_command(&e, &format!("cat {i}/ok.txt"), None).unwrap();
    assert_eq!(ok.argv[1], format!("{i}/ok.txt"));
    let new = match_command(&e, &format!("cat {i}/new/file"), None).unwrap();
    assert_eq!(new.argv[1], format!("{i}/new/file"), "a path that does not exist yet");
    for bad in [
        format!("cat {i}/../out/secret"),
        format!("cat {i}/./ok.txt"),
        format!("cat {i}//ok.txt"),
        format!("cat {i}/link/secret"),
        format!("cat {i}/dangling"),
        format!("cat {i}/"),
        "cat ok.txt".to_string(),
        format!("cat {}", outside.join("secret").display()),
        "cat -n".to_string(),
    ] {
        assert!(match_command(&e, &bad, None).is_err(), "{bad}");
    }
}

#[test]
fn integers_names_and_the_trailing_list() {
    let e = vec![hand("j", &real("/usr/bin/ls"), vec![Pattern::Integer { min: 1, max: 100 }, Pattern::Name {}], Some(Rest { pattern: Pattern::OneOf { values: vec!["-a".into(), "-l".into()] }, max: 2 }))];
    assert!(match_command(&e, "ls 007 my-file.txt", None).is_ok());
    assert!(match_command(&e, "ls 100 a -a -l", None).is_ok());
    for bad in ["ls 0 a", "ls 101 a", "ls -1 a", "ls 1e3 a", "ls 1 -x", "ls 1 .hidden", "ls 1 a/b", "ls 1 a -a -l -a", "ls 1 a -r", "ls 1"] {
        assert!(match_command(&e, bad, None).is_err(), "{bad}");
    }
}

#[test]
fn another_program_or_a_planted_one_never_matches() {
    let dir = tempfile::tempdir().unwrap();
    let planted = dir.path().join("ls");
    crate::testkit::write_program(&planted, "#!/bin/sh\necho planted\n");
    assert!(match_command(&ls_la(), &format!("{} -la", planted.display()), None).is_err());
    assert!(match_command(&ls_la(), "./ls -la", Some(&dir.path().to_string_lossy())).is_err());
    assert!(match_command(&ls_la(), "cat -la", None).is_err());
    // The first entry in list order wins.
    let two = vec![hand("a", &real("/usr/bin/ls"), vec![Pattern::Name {}], None), hand("b", &real("/usr/bin/ls"), vec![lit("x")], None)];
    assert_eq!(match_command(&two, "ls x", None).unwrap().id, "a");
}

/// #309: an install and a search of the whole disk never match, even an entry written into the file by hand.
#[test]
fn an_install_or_a_whole_disk_search_never_matches() {
    let entries = vec![hand("al_find", &real("/usr/bin/find"), vec![lit("/"), lit("-name"), lit("carla")], None)];
    let why = match_command(&entries, "find / -name carla", None).unwrap_err();
    assert!(why.contains("whole disk"), "{why}");
    let why = match_command(&ls_la(), "apt-get install carla", None).unwrap_err();
    assert!(why.contains("installs software (apt-get: carla)"), "{why}");
}
