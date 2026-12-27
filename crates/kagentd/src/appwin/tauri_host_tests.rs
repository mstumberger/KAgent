use std::path::Path;
use std::time::Duration;

use super::*;

#[test]
fn the_browser_hosts_the_window_unless_the_setting_says_tauri_and_the_host_is_installed() {
    let bin = PathBuf::from("/opt/kagent/kagent-window");
    assert_eq!(WindowHost::default(), WindowHost::Browser, "the browser until T4");
    assert_eq!(choose(WindowHost::Browser, Some(bin.clone())), Chosen::Browser, "an installed host is not used by itself");
    assert_eq!(choose(WindowHost::Tauri, Some(bin.clone())), Chosen::Tauri(bin));
    assert_eq!(choose(WindowHost::Tauri, None), Chosen::BrowserInstead);
    assert_eq!(serde_json::to_value(WindowHost::Tauri).unwrap(), "tauri");
    assert!(serde_json::from_value::<WindowHost>(serde_json::json!("electron")).is_err());
}

#[test]
fn the_host_is_found_next_to_the_daemon_first() {
    let d = tempfile::tempdir().unwrap();
    let path_one = PathBuf::from("/usr/bin/kagent-window");
    assert_eq!(find(Some(d.path()), |_| Some(path_one.clone()), None), Some(path_one.clone()), "none beside the daemon: the PATH");
    std::fs::write(d.path().join(BINARY), "").unwrap();
    assert_eq!(find(Some(d.path()), |_| Some(path_one.clone()), None), Some(d.path().join(BINARY)));
    assert_eq!(find(None, |_| None, None), None);
}

#[test]
fn the_lines_to_the_host() {
    let first = open_line("http://127.0.0.1:7878/?app&compact#ticket=t", Mode::Compact, Place::At(Geom { x: 1, y: 2, w: 340, h: 460 }), Path::new("/d/window-profile"));
    assert!(first.ends_with('\n') && first.matches('\n').count() == 1);
    let v: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(v, serde_json::json!({"cmd": "open", "url": "http://127.0.0.1:7878/?app&compact#ticket=t", "mode": "compact", "place": {"x": 1, "y": 2, "w": 340, "h": 460}, "dataDir": "/d/window-profile"}));
    let v: serde_json::Value = serde_json::from_str(&open_line("u", Mode::Full, Place::Default, Path::new("/p"))).unwrap();
    assert!(v.get("place").is_none() && v["mode"] == "full");
    assert_eq!(change_lines(Mode::Hidden, Place::Keep, false, false), vec![line("hide")]);
    assert_eq!(change_lines(Mode::Full, Place::Keep, false, true), vec![line("show")], "the same mode and place: only shown");
    assert_eq!(change_lines(Mode::Full, Place::Default, false, false), vec!["{\"cmd\":\"mode\",\"mode\":\"full\"}\n".to_string()], "held: not shown before the page is ready");
    assert_eq!(change_lines(Mode::Full, Place::Keep, true, false), vec!["{\"cmd\":\"mode\",\"mode\":\"full\",\"veil\":true}\n".to_string()], "a switch: see-through, and no show before the page painted");
    assert_eq!(change_lines(Mode::Hidden, Place::Default, true, false), vec![line("hide")], "a hide is never a veil");
    let c = change_lines(Mode::Compact, Place::At(Geom { x: 5, y: 6, w: 300, h: 400 }), false, true);
    assert_eq!(c.len(), 2);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&c[0]).unwrap()["place"]["w"], 300);
    assert_eq!(c[1], line("show"));
    assert_eq!(line("quit"), "{\"cmd\":\"quit\"}\n");
}

fn hex64(s: &str) -> bool {
    s.as_bytes().windows(64).any(|w| w.iter().all(u8::is_ascii_hexdigit))
}

/// Security (token-guard.md section 4.1): the host is started with its path alone, and the ticket reaches it on standard
/// input only. A stand-in host records its own command line, environment and first input line from `/proc`.
#[tokio::test]
async fn the_ticket_reaches_the_host_on_standard_input_only() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("seen");
    std::fs::create_dir_all(&out).unwrap();
    let host = d.path().join(BINARY);
    let o = out.display();
    kagent_core::testkit::write_program(&host, format!("#!/bin/sh\ncat /proc/$$/cmdline > {o}/cmdline\ncat /proc/$$/environ > {o}/environ\nhead -n 1 > {o}/stdin.part && mv {o}/stdin.part {o}/stdin\n"));
    let w = AppWindows::new(d.path(), 7878);
    w.launch_tauri(&host, Mode::Compact, "compact&resume", "", false, None).await.unwrap();
    let mut first = String::new();
    for _ in 0..100 {
        if let Ok(s) = std::fs::read_to_string(out.join("stdin")) {
            first = s;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let v: serde_json::Value = serde_json::from_str(&first).expect("the open line on standard input");
    let url = v["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:7878/?app&compact&resume#ticket="), "{url}");
    let ticket = url.split("#ticket=").nth(1).unwrap();
    assert_eq!(ticket.len(), 64);
    assert_eq!(v["dataDir"], profile(d.path()).display().to_string());
    let cmdline = std::fs::read(out.join("cmdline")).unwrap();
    let environ = std::fs::read(out.join("environ")).unwrap();
    for (what, bytes) in [("command line", &cmdline), ("environment", &environ)] {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(ticket), "the ticket is in the host's {what}");
        assert!(!hex64(&text), "a 64 hex secret (a ticket or the API token) is in the host's {what}");
        assert!(!text.to_lowercase().contains("ticket=") && !text.contains("token="), "{what}: {text}");
    }
    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).collect();
    assert_eq!(args.last().copied(), Some(host.display().to_string().as_bytes()), "the host's path is its only argument (after the shell)");
    assert!(w.tickets().redeem(ticket, std::time::Instant::now()), "the ticket on standard input opens the window, once");
    assert!(w.gate.lock().unwrap().is_held(), "the window stays invisible until the page is ready");
    w.close();
}

#[test]
fn the_host_runs_alone_in_its_scope_under_systemd() {
    let a = command_line(Path::new("/usr/bin/kagent-window"), true, Some(Path::new("/usr/bin/systemd-run")));
    assert_eq!(a, super::scope::scope_line(vec!["/usr/bin/kagent-window".into()], Path::new("/usr/bin/systemd-run"), "KAgent window", kagent_core::sandbox::sysrun::installed_at("/usr/bin/systemd-run")));
    assert_eq!(a[..6], ["/usr/bin/systemd-run", "--user", "--scope", "--collect", "--quiet", "--description=KAgent window"]);
    assert_eq!(a[a.len() - 2..], ["--", "/usr/bin/kagent-window"]);
    assert_eq!(command_line(Path::new("/x/kagent-window"), false, None), ["/x/kagent-window"]);
}

/// A running host is told the mode, is shown only when the page is ready, is hidden, and ends on `quit` (a stand-in host
/// records every line it is sent).
#[tokio::test]
async fn a_running_host_is_told_the_mode_shown_when_ready_and_quit_on_close() {
    let d = tempfile::tempdir().unwrap();
    let lines = d.path().join("lines");
    let host = d.path().join(BINARY);
    kagent_core::testkit::write_program(&host, format!("#!/bin/sh\ncat > {}\n", lines.display()));
    let w = std::sync::Arc::new(AppWindows::new(d.path(), 7878));
    assert!(!w.tauri_running(), "no host yet: the browser's path");
    w.launch_tauri(&host, Mode::Compact, "compact", "", false, None).await.unwrap();
    assert!(w.tauri_running());
    // A host just started has its mode and place in its first line: nothing more is sent, and it is held for the page.
    w.apply(Mode::Compact, Place::At(Geom { x: 1, y: 2, w: 340, h: 460 })).await;
    assert!(w.gate.lock().unwrap().is_held());
    assert!(w.page_ready(), "the window was held for the page");
    w.spawn_show();
    wait_open(&w).await;
    // The main window: the page's layout changes, so the host is told to keep the window see-through until the page painted it.
    w.apply(Mode::Full, Place::Default).await;
    assert!(w.gate.lock().unwrap().is_held(), "a switch holds the window");
    assert!(w.page_ready());
    w.spawn_show();
    wait_open(&w).await;
    w.apply(Mode::Hidden, Place::Keep).await;
    w.close_browser().await;
    assert!(w.child_ended() && !w.tauri_running(), "the host ended with its input");
    let got: Vec<serde_json::Value> = std::fs::read_to_string(&lines).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let cmds: Vec<&str> = got.iter().map(|v| v["cmd"].as_str().unwrap()).collect();
    assert_eq!(cmds, ["open", "show", "mode", "show", "hide", "quit"], "{got:?}");
    assert_eq!((got[2]["mode"].as_str(), got[2]["veil"].as_bool()), (Some("full"), Some(true)));
}

async fn wait_open(w: &AppWindows) {
    for _ in 0..100 {
        if !w.gate.lock().unwrap().is_held() {
            tokio::time::sleep(Duration::from_millis(60)).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the window was not shown");
}

#[test]
fn the_profile_folder_is_private_to_the_owner_new_or_old() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let d = tempfile::tempdir().unwrap();
    let p = profile(d.path());
    ensure_profile(&p).unwrap();
    assert_eq!(mode(&p), 0o700, "a new profile folder");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    ensure_profile(&p).unwrap();
    assert_eq!(mode(&p), 0o700, "an old one made with the default mode is tightened");
}

/// A host that writes what a real one writes and what it must not (junk, a line without an end, a place of the other mode): the
/// daemon keeps the place of its mode and nothing else; a killed host is let go and a new one can be started.
#[tokio::test]
async fn the_hosts_places_are_kept_its_junk_is_ignored_and_a_killed_host_is_replaced() {
    let d = tempfile::tempdir().unwrap();
    let host = d.path().join(BINARY);
    let script = concat!(
        "#!/bin/sh\nhead -n 1 > /dev/null\n",
        "echo '{\"ev\":\"opened\"}'\n",
        "echo '{\"ev\":\"place\",\"mode\":\"compact\",\"x\":7,\"y\":8,\"w\":340,\"h\":460,\"maximized\":false}'\n",
        "echo 'garbage'\necho '{\"ev\":\"place\",\"mode\":\"full\",\"x\":1,\"y\":2,\"w\":1200,\"h\":820}'\n",
        "echo '{\"ev\":\"permission\",\"asked\":\"Microphone\",\"allowed\":true}'\n",
        "head -c 20000 /dev/zero | tr '\\0' x; echo\n",
        "echo '{\"ev\":\"place\",\"mode\":\"compact\",\"x\":9,\"y\":10,\"w\":345,\"h\":465,\"maximized\":false}'\n",
        "cat > /dev/null\n"
    );
    kagent_core::testkit::write_program(&host, script);
    let w = std::sync::Arc::new(AppWindows::new(d.path(), 7878));
    w.watch_host();
    *w.mode.lock().unwrap() = Mode::Compact;
    w.launch_tauri(&host, Mode::Compact, "compact", "", false, None).await.unwrap();
    let want = Some(Geom { x: 9, y: 10, w: 345, h: 465 });
    for _ in 0..200 {
        if w.saved().compact == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(w.saved().compact, want, "the last good place of the mode in use");
    assert_eq!(w.saved().full, None, "a place of the other mode is not kept");
    assert!(w.tauri_running());
    // Killed: the daemon lets go of it, shows nothing as open, and starts a new one in the same way.
    let pid = w.pid().expect("the host's process");
    let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    for _ in 0..200 {
        if !w.tauri_running() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!w.tauri_running() && w.child_ended(), "the daemon noticed the host is gone");
    assert_eq!(w.current_mode(), Mode::Hidden);
    assert!(!w.gate.lock().unwrap().is_held());
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    assert!(w.tauri_running(), "a new host after a killed one");
    assert_ne!(w.pid(), Some(pid));
    w.close();
}

/// How often the window was said to be out of sight.
fn out_of_sight(w: &AppWindows) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    let told = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = told.clone();
    w.when_out_of_sight(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    told
}

#[tokio::test]
async fn a_host_that_ends_while_it_was_shown_is_out_of_sight() {
    let d = tempfile::tempdir().unwrap();
    let host = d.path().join(BINARY);
    kagent_core::testkit::write_program(&host, "#!/bin/sh\nhead -n 1 > /dev/null\n");
    let w = std::sync::Arc::new(AppWindows::new(d.path(), 7878));
    let gone = out_of_sight(&w);
    w.watch_host();
    *w.mode.lock().unwrap() = Mode::Full;
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    for _ in 0..200 {
        if w.child_ended() && w.current_mode() == Mode::Hidden {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!((w.current_mode(), gone.load(std::sync::atomic::Ordering::SeqCst)), (Mode::Hidden, 1));
}

#[tokio::test]
async fn the_close_of_the_window_manager_is_a_hide_in_the_daemon() {
    let d = tempfile::tempdir().unwrap();
    let host = d.path().join(BINARY);
    kagent_core::testkit::write_program(&host, "#!/bin/sh\nhead -n 1 > /dev/null\necho '{\"ev\":\"closeRequested\"}'\ncat > /dev/null\n");
    let w = std::sync::Arc::new(AppWindows::new(d.path(), 7878));
    let gone = out_of_sight(&w);
    w.watch_host();
    *w.mode.lock().unwrap() = Mode::Full;
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    for _ in 0..200 {
        if w.current_mode() == Mode::Hidden {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(w.current_mode(), Mode::Hidden, "Alt+F4 hid the window: the daemon knows");
    assert!(w.hidden_since().is_some(), "the count to the end of the host starts");
    assert_eq!(gone.load(std::sync::atomic::Ordering::SeqCst), 1, "and what stood for the shown window ends (remote.md section 7.6)");
    assert!(w.tauri_running(), "the host and its page live on until the delay is over");
    w.close();
}
