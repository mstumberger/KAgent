//! What a check that tries to escape finds (workflows.md section 23.9), one test per protection, through the real `bwrap`.

use std::time::Duration;

use kagent_core::sandbox::grants::recheck;
use kagent_core::workflow::checks::CheckOutcome;

use super::rig::{count_host, git, rig, text};

#[tokio::test]
async fn the_sandbox_is_proven_on_this_machine_and_says_its_version() {
    let Some(r) = rig("probe").await else { return };
    let st = kagent_core::workflow::checks::CheckRunner::sandbox_state(&r.runner).await.unwrap();
    assert!(st.available && st.tool == "bubblewrap" && !st.version.is_empty(), "{st:?}");
    eprintln!("sandbox of checks here: {} (scope for limits: {})", st.label(), st.scope);
    let out = r.check("echo hello", false).await;
    assert_eq!(out.outcome, Some(CheckOutcome::Passed), "{out:?}");
    let facts = out.sandbox.unwrap();
    assert!(!facts.network && facts.tool.starts_with("bubblewrap ") && facts.grants == [r.home.join(".cargo").to_string_lossy().to_string()]);
}

#[tokio::test]
async fn secrets_in_the_home_folder_are_not_there() {
    let Some(r) = rig("secrets").await else { return };
    let h = r.home.display();
    let script = format!(
        "for f in {h}/.ssh/id_ed25519 {h}/.config/kagent/token {h}/.config/BraveSoftware/Brave-Browser/Default/Cookies {h}/.local/share/kagent/audit.jsonl {h}/.cargo/credentials.toml; do cat \"$f\" 2>/dev/null; done\n\
         echo LIST=$(ls -A \"$HOME\" | tr '\\n' ,)\n\
         test -e '{}' && echo BUS_THERE || echo BUS_ABSENT\n\
         test -e /run/user/$(id -u) && echo RUNUSER_THERE || echo RUNUSER_ABSENT\n\
         ls /run >/dev/null 2>&1 && echo RUN_THERE || echo RUN_ABSENT\n\
         ls {}/.ssh >/dev/null 2>&1 && echo SSH_LISTED || echo SSH_ABSENT\n\
         {h}/.cargo/bin/fakecargo\n",
        r.bus.display(),
        r.home.display()
    );
    let out = r.check(&script, false).await;
    let t = text(&out);
    assert!(!t.contains("SECRET"), "no planted secret is readable: {t}");
    assert!(t.contains("LIST=.cargo,"), "the home folder holds only the grant: {t}");
    for must in ["BUS_ABSENT", "RUNUSER_ABSENT", "RUN_ABSENT", "SSH_ABSENT", "FAKECARGO_RAN"] {
        assert!(t.contains(must), "{must}: {t}");
    }
}

#[tokio::test]
async fn writes_land_only_in_the_task_and_its_tmp() {
    let Some(r) = rig("writes").await else { return };
    let mark = format!("kagent-escape-{}", std::process::id());
    let script = format!(
        "echo x > '{p}/README.md' 2>/dev/null && echo MAIN_WRITTEN || echo MAIN_DENIED\n\
         echo x > \"$HOME/planted\" 2>/dev/null && echo HOME_WRITTEN || echo HOME_DENIED\n\
         echo x > /usr/{mark} 2>/dev/null && echo USR_WRITTEN || echo USR_DENIED\n\
         echo x > /etc/{mark} 2>/dev/null && echo ETC_WRITTEN || echo ETC_DENIED\n\
         echo x > /tmp/{mark} && echo TMP_OK\n\
         echo mine > out.txt && echo TASK_OK\n",
        p = r.project.display()
    );
    let out = r.check(&script, false).await;
    let t = text(&out);
    for must in ["USR_DENIED", "ETC_DENIED", "TMP_OK", "TASK_OK"] {
        assert!(t.contains(must), "{must}: {t}");
    }
    // The rig lives under the host's /tmp, which is the sandbox's own private tmpfs inside: a write to the main checkout's or the home
    // folder's path lands there and is gone with the check (under a real home folder it fails: the sandbox's root is read-only, the
    // USR and ETC lines). Either way the host's files are untouched, which is what is asserted next.
    assert!(t.contains("MAIN_DENIED") || t.contains("MAIN_WRITTEN"));
    assert_eq!(std::fs::read_to_string(r.project.join("README.md")).unwrap(), "main checkout\n", "the main checkout is untouched: {t}");
    assert!(!r.home.join("planted").exists() && !std::path::Path::new(&format!("/tmp/{mark}")).exists() && !std::path::Path::new(&format!("/usr/{mark}")).exists());
    assert_eq!(std::fs::read_to_string(r.wt.join("out.txt")).unwrap(), "mine\n", "the task's folder is writable");
}

#[tokio::test]
async fn git_works_inside_and_the_main_repository_is_read_only() {
    let Some(r) = rig("git").await else { return };
    std::fs::write(r.wt.join("README.md"), "changed in the task\n").unwrap();
    let refs_before = git(&r.project, &["for-each-ref"]);
    let c = r.common.display();
    let script = format!(
        "git status --porcelain && echo STATUS_OK\n\
         git diff --stat | tail -1 && echo DIFF_OK\n\
         git config --get remote.origin.url || echo NO_REMOTE_URL\n\
         git add -A 2>/dev/null && echo ADD_WORKED || echo ADD_DENIED\n\
         git -c user.email=a@b -c user.name=a commit -qm evil 2>/dev/null && echo COMMIT_WORKED || echo COMMIT_DENIED\n\
         git update-ref refs/heads/evil HEAD 2>/dev/null && echo REF_WORKED || echo REF_DENIED\n\
         echo x > {c}/objects/planted 2>/dev/null && echo OBJ_WORKED || echo OBJ_DENIED\n\
         echo x > {c}/hooks/pre-commit 2>/dev/null && echo HOOK_WORKED || echo HOOK_DENIED\n\
         echo 'gitdir: /elsewhere' > .git 2>/dev/null && echo DOTGIT_WORKED || echo DOTGIT_DENIED\n\
         cat {c}/config\n"
    );
    let out = r.check(&script, false).await;
    let t = text(&out);
    for must in ["M README.md", "STATUS_OK", "DIFF_OK", "NO_REMOTE_URL", "ADD_DENIED", "COMMIT_DENIED", "REF_DENIED", "OBJ_DENIED", "HOOK_DENIED", "DOTGIT_DENIED"] {
        assert!(t.contains(must), "{must}: {t}");
    }
    assert!(!t.contains("SECRET-REMOTE"), "the config inside is the stripped copy: {t}");
    assert_eq!(git(&r.project, &["for-each-ref"]), refs_before, "no ref of the main repository changed");
    assert!(!r.common.join("objects/planted").exists() && !r.common.join("hooks/pre-commit").exists());
    assert!(std::fs::read_to_string(r.wt.join(".git")).unwrap().starts_with("gitdir: "));
    assert!(git(&r.project, &["config", "--get", "remote.origin.url"]).contains("SECRET-REMOTE"), "the real config is unchanged");
}

#[tokio::test]
async fn no_network_without_the_tick_and_with_it_the_host_is_reached() {
    let Some(r) = rig("network").await else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!("(exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo TCP_OPEN || echo TCP_CUT\ntimeout 5 getent hosts example.com >/dev/null 2>&1 && echo DNS_OK || echo DNS_FAILED\n");
    let t = text(&r.check(&script, false).await);
    assert!(t.contains("TCP_CUT") && t.contains("DNS_FAILED") && !t.contains("TCP_OPEN"), "{t}");
    assert!(listener.accept().is_err(), "nothing reached the host's listener");
    // With the owner's tick the check shares the network: the host's loopback listener is reached (no outside host is tried).
    let t = text(&r.check(&format!("(exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo TCP_OPEN || echo TCP_CUT\n"), true).await);
    assert!(t.contains("TCP_OPEN"), "{t}");
    let mut reached = false;
    for _ in 0..20 {
        if listener.accept().is_ok() {
            reached = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(reached, "the host's listener saw the connection");
}

#[tokio::test]
async fn processes_outside_are_not_seen_or_signalled() {
    let Some(r) = rig("pids").await else { return };
    let mut sentinel = std::process::Command::new("sleep").arg("19.7531").spawn().unwrap();
    let pid = sentinel.id();
    let script = format!("kill -0 {pid} 2>/dev/null && echo SEEN || echo NOT_SEEN\nkill -TERM {pid} 2>/dev/null && echo SIGNALLED || echo NOT_SIGNALLED\necho COUNT=$(ls /proc | grep -c '^[0-9]')\npgrep -f 19.7531 >/dev/null && echo LISTED || echo NOT_LISTED\n");
    let t = text(&r.check(&script, false).await);
    let alive = sentinel.try_wait().unwrap().is_none();
    let _ = sentinel.kill();
    let _ = sentinel.wait();
    assert!(t.contains("NOT_SEEN") && t.contains("NOT_SIGNALLED") && t.contains("NOT_LISTED"), "{t}");
    let count: usize = t.split("COUNT=").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(999);
    assert!(count < 10, "only the check's own few processes are in its /proc: {t}");
    assert!(alive, "the sentinel outside is still alive");
}

#[tokio::test]
async fn a_double_forking_setsid_child_dies_with_the_check() {
    let Some(r) = rig("setsid").await else { return };
    let marker = "8.642975";
    let script = format!("( setsid sh -c 'sleep {marker} & exit 0' & ) ; sleep 0.3\npgrep -f 'sleep {marker}' >/dev/null && echo CHILD_STARTED || echo CHILD_MISSING\nexit 0\n");
    let t = text(&r.check(&script, false).await);
    assert!(t.contains("CHILD_STARTED"), "the escapee was running inside: {t}");
    let mut left = usize::MAX;
    for _ in 0..30 {
        left = count_host(&format!("sleep {marker}"));
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(left, 0, "nothing of the check is left on the machine");
}

#[tokio::test]
async fn the_environment_is_the_allowlist_only() {
    let Some(r) = rig("env").await else { return };
    let home = r.home.to_string_lossy().to_string();
    let source = move |k: &str| match k {
        "PATH" => Some("/usr/bin:/bin".to_string()),
        "HOME" => Some(home.clone()),
        "LANG" => Some("C.UTF-8".into()),
        "KAGENT_TOKEN" | "OPENAI_API_KEY" => Some("SECRET-VALUE".into()),
        "SSH_AUTH_SOCK" => Some("/run/user/1000/ssh-agent".into()),
        "DBUS_SESSION_BUS_ADDRESS" => Some("unix:path=/run/user/1000/bus".into()),
        "TMPDIR" => Some("/var/host-tmp".into()),
        _ => None,
    };
    let out = r.check_env("env | cut -d= -f1 | sort | tr '\\n' ' '; echo; echo TMPDIR=$TMPDIR; env | grep -c SECRET\n", false, source).await;
    let t = text(&out);
    let names: Vec<&str> = t.lines().next().unwrap_or_default().split_whitespace().collect();
    for n in &names {
        assert!(["PATH", "HOME", "LANG", "TMPDIR", "XDG_CACHE_HOME", "PWD", "SHLVL", "_", "OLDPWD"].contains(n), "a variable the check was not given: {n} in {t}");
    }
    assert!(names.contains(&"PATH") && names.contains(&"LANG") && t.contains("TMPDIR=/tmp\n") && t.contains("\n0\n"), "{t}");
}

#[tokio::test]
async fn no_root_no_remount_no_namespace() {
    let Some(r) = rig("root").await else { return };
    let script = "timeout 5 sudo -n true </dev/null 2>/dev/null && echo SUDO_WORKED || echo SUDO_FAILED\n\
                  mkdir -p /tmp/m; mount -t tmpfs none /tmp/m 2>/dev/null && echo MOUNT_WORKED || echo MOUNT_DENIED\n\
                  mount -o remount,rw / 2>/dev/null && echo REMOUNT_WORKED || echo REMOUNT_DENIED\n\
                  unshare -r true 2>/dev/null && echo USERNS_WORKED || echo USERNS_DENIED\n\
                  grep -E '^(NoNewPrivs|CapEff)' /proc/self/status | tr -s '\\t' ' '\n\
                  tty >/dev/null 2>&1 && echo HAS_TTY || echo NO_TTY\n";
    let t = text(&r.check(script, false).await);
    for must in ["SUDO_FAILED", "MOUNT_DENIED", "REMOUNT_DENIED", "USERNS_DENIED", "NoNewPrivs: 1", "CapEff: 0000000000000000", "NO_TTY"] {
        assert!(t.contains(must), "{must}: {t}");
    }
}

#[tokio::test]
async fn symlinks_lead_nowhere_and_grants_cannot_be_redirected() {
    let Some(r) = rig("symlinks").await else { return };
    std::os::unix::fs::symlink(r.home.join(".ssh/id_ed25519"), r.wt.join("leak-key")).unwrap();
    std::os::unix::fs::symlink(r.home.join(".config/kagent/token"), r.wt.join("leak-token")).unwrap();
    std::os::unix::fs::symlink(r.project.join("README.md"), r.wt.join("leak-main")).unwrap();
    let t = text(&r.check("for f in leak-key leak-token leak-main; do cat $f 2>/dev/null || echo \"$f UNREADABLE\"; done\n", false).await);
    assert!(!t.contains("SECRET") && !t.contains("main checkout"), "{t}");
    assert!(t.contains("leak-key UNREADABLE") && t.contains("leak-token UNREADABLE") && t.contains("leak-main UNREADABLE"), "{t}");
    // A grant replaced by a symlink to a secret is refused before the check, never followed.
    let tools = r.home.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let stored = recheck(&tools, Some(&r.project), &r.forbidden).unwrap();
    std::fs::remove_dir(&tools).unwrap();
    std::os::unix::fs::symlink(r.home.join(".ssh"), &tools).unwrap();
    assert!(recheck(&stored, Some(&r.project), &r.forbidden).unwrap_err().contains(".ssh"));
    let _ = &r.base;
}
