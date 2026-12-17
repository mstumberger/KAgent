use super::*;

#[test]
fn the_project_of_an_ide_title_for_each_ide() {
    for (class, title, want) in [
        ("jetbrains-idea", "KAgent \u{2013} main.rs", Some("KAgent")),
        ("jetbrains-rustrover", "kagent [~/SystemInterface/KAgent] \u{2013} crates/kagentd/src/main.rs", Some("kagent")),
        ("jetbrains-idea", "cybernoc-core", Some("cybernoc-core")),
        ("jetbrains-idea", "Welcome to IntelliJ IDEA", None),
        ("jetbrains-toolbox", "Toolbox", None),
        ("code", "main.rs - KAgent - Visual Studio Code", Some("KAgent")),
        ("code", "\u{25cf} main.rs - KAgent - Visual Studio Code", Some("KAgent")),
        ("code", "KAgent - Visual Studio Code", Some("KAgent")),
        ("code", "main.rs - KAgent [SSH: box] - Visual Studio Code", Some("KAgent")),
        ("code", "main.rs - Visual Studio Code", None),
        ("code", "Welcome - Visual Studio Code", None),
        ("Cursor", "main.rs - KAgent - Cursor", Some("KAgent")),
        ("code-oss", "main.rs - web - Code - OSS", Some("web")),
        ("sublime_text", "~/src/kagent/main.rs (KAgent) - Sublime Text", Some("KAgent")),
        ("sublime_text", "untitled", None),
        ("firefox", "KAgent - Mozilla Firefox", None),
    ] {
        assert_eq!(ide_project(class, title).as_deref(), want, "{class}: {title}");
    }
}

#[test]
fn a_call_is_told_by_the_window() {
    for (class, title) in [("zoom", "Zoom Meeting"), ("brave-browser", "Meet - abc-defg-hij - Brave"), ("slack", "Huddle with Ana - Slack"), ("firefox", "Daily | Microsoft Teams meeting - Firefox")] {
        assert!(is_call(class, title), "{class}: {title}");
    }
    for (class, title) in [("code", "main.rs - KAgent - Visual Studio Code"), ("slack", "#team-be - Slack"), ("brave-browser", "Meet the team - Company blog - Brave")] {
        assert!(!is_call(class, title), "{class}: {title}");
    }
}

#[test]
fn terminals_are_known_by_class() {
    for c in ["konsole", "Alacritty", "kitty", "gnome-terminal-server", "org.wezfurlong.wezterm", "xterm"] {
        assert!(is_terminal(c), "{c}");
    }
    assert!(!is_terminal("firefox") && !is_terminal("code"));
}

/// A `/proc` of one terminal (pid 100) with a shell (101) that runs `vim` (102) in `work`, as the kernel writes it.
fn proc_tree(root: &Path, work: &Path, other_tab: bool) {
    let p = |pid: u32, ppid: u32, pgrp: i64, tty: i64, tpgid: i64, cwd: &Path, kids: &str| {
        let dir = root.join(pid.to_string());
        std::fs::create_dir_all(dir.join("task").join(pid.to_string())).unwrap();
        std::fs::write(dir.join("task").join(pid.to_string()).join("children"), kids).unwrap();
        // `pid (comm) state ppid pgrp session tty_nr tpgid ...`; the name may hold spaces and brackets.
        std::fs::write(dir.join("stat"), format!("{pid} (my (shell)) S {ppid} {pgrp} {pgrp} {tty} {tpgid} 4194304 100 0 0 0\n")).unwrap();
        std::os::unix::fs::symlink(cwd, dir.join("cwd")).unwrap();
    };
    let home = root.join("elsewhere");
    std::fs::create_dir_all(&home).unwrap();
    p(100, 1, 100, 0, -1, &home, if other_tab { "101 103 " } else { "101 " });
    p(101, 100, 101, 34816, 102, &home, "102 ");
    p(102, 101, 102, 34816, 102, work, "");
    if other_tab {
        p(103, 100, 103, 34817, 103, &home, "");
    }
}

#[test]
fn the_folder_of_the_foreground_program_of_a_terminal() {
    let d = tempfile::tempdir().unwrap();
    let work = d.path().join("work/kagent");
    std::fs::create_dir_all(&work).unwrap();
    let proc = d.path().join("proc");
    proc_tree(&proc, &work, false);
    assert_eq!(terminal_cwd(&proc, 100).as_deref(), Some(work.as_path()), "vim is in front, not the shell it runs from");
    assert_eq!(terminal_cwd(&proc, 4242), None, "a process that is not there");
}

#[test]
fn two_tabs_that_both_have_a_foreground_program_are_no_answer_and_no_guess() {
    let d = tempfile::tempdir().unwrap();
    let work = d.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let proc = d.path().join("proc");
    proc_tree(&proc, &work, true);
    assert_eq!(terminal_cwd(&proc, 100), None);
}

#[test]
fn the_branch_of_a_repository_a_worktree_and_a_detached_head() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("src/deep")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/feature/KA-31-time-tracker\n").unwrap();
    assert_eq!(git_of(&repo.join("src/deep")), Some((repo.clone(), "feature/KA-31-time-tracker".into())));
    std::fs::write(repo.join(".git/HEAD"), "0123456789abcdef0123456789abcdef01234567\n").unwrap();
    assert_eq!(git_of(&repo).unwrap().1, "(detached)");
    // A worktree: `.git` is a file that names the folder of its own HEAD.
    let wt = d.path().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let gitdir = repo.join(".git/worktrees/wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/CYB-77-other\n").unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    assert_eq!(git_of(&wt), Some((wt.clone(), "CYB-77-other".into())));
    assert_eq!(git_of(d.path()), None);
}

#[test]
fn a_project_is_found_one_or_two_levels_under_a_work_folder() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("CyberGrid");
    std::fs::create_dir_all(root.join("kagent")).unwrap();
    std::fs::create_dir_all(root.join("clients/iot-hub")).unwrap();
    let roots = [root.clone()];
    assert_eq!(find_project_dir("kagent", &roots), Some(root.join("kagent")));
    assert_eq!(find_project_dir("iot-hub", &roots), Some(root.join("clients/iot-hub")));
    assert_eq!(find_project_dir("nothing", &roots), None);
    assert_eq!(find_project_dir("../etc", &roots), None, "a name is never a path");
}

#[test]
fn the_detail_of_an_ide_window_and_of_a_window_with_no_project() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("CyberGrid/kagent");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/KA-31-x\n").unwrap();
    let roots = [d.path().join("CyberGrid")];
    let mut find = |n: &str| find_project_dir(n, &roots);
    let got = detail_of("jetbrains-idea", "kagent \u{2013} main.rs", 1, d.path(), &mut find);
    assert_eq!(got, Detail { project: "kagent".into(), folder: repo.display().to_string(), branch: "KA-31-x".into() });
    let unknown = detail_of("code", "main.rs - elsewhere - Visual Studio Code", 1, d.path(), &mut find);
    assert_eq!(unknown, Detail { project: "elsewhere".into(), ..Default::default() });
    assert_eq!(detail_of("brave-browser", "GitHub - Brave", 1, d.path(), &mut find), Detail::default());
}
