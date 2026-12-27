use super::*;

#[test]
fn argv_scripts_and_geometry() {
    let a = argv("/usr/bin/brave-browser", Path::new("/d/app-profile"), "http://127.0.0.1:7878/?app&compact#ticket=t", true, false);
    assert!(a.contains(&format!("--class={}", class())) && a.contains(&"--window-size=340,460".to_string()));
    let s = kwin_mode_script(Mode::Compact, Place::At(Geom { x: 10, y: 20, w: 340, h: 460 }));
    assert!(kwin_mode_script(Mode::Compact, Place::Default).contains("workspace.clientArea(KWin.PlacementArea"));
    assert!(s.contains(&format!(r#"String(w.resourceClass) !== "{}""#, class())) && s.contains("w.keepAbove = true") && s.contains("width: 340, height: 460"));
    assert!(kwin_mode_script(Mode::Full, Place::Keep).contains("w.keepAbove = false"));
    assert!(kwin_mode_script(Mode::Full, Place::Keep).contains("w.noBorder = true"), "the main window is frameless too (shell.md section 10.9)");
    assert!(!kwin_mode_script(Mode::Full, Place::Keep).contains("noBorder = false"));
    assert!(kwin_mode_script(Mode::Compact, Place::Keep).contains("w.noBorder = true"), "the widget is frameless");
    assert!(kwin_mode_script(Mode::Compact, Place::Keep).contains("w.setMaximize(false, false);"), "the widget is never maximized");
    assert!(kwin_mode_script(Mode::Hidden, Place::Keep).contains("w.minimized = true"));
    assert_eq!(default_compact(2560, 1440), Geom { x: 2196, y: 916, w: 340, h: 460 });
    assert_eq!(centered_full(2560, 1440), Geom { x: 680, y: 310, w: 1200, h: 820 });
    let g = parse_xwininfo("  Absolute upper-left X:  1556\n  Absolute upper-left Y:  885\n  Width: 340\n  Height: 432\n").unwrap();
    assert_eq!(g, Geom { x: 1556, y: 885, w: 340, h: 432 });
    assert_eq!(Mode::parse("tray"), Some(Mode::Hidden));
    let g = Geom { x: 100, y: 100, w: 400, h: 300 };
    assert_eq!(resized(g, 50, 20, DragKind::resize_from("se"), (200, 200)), Geom { x: 100, y: 100, w: 450, h: 320 });
    assert_eq!(resized(g, 50, 0, DragKind::resize_from("w"), (200, 200)), Geom { x: 150, y: 100, w: 350, h: 300 }, "left edge: right side stays");
    assert_eq!(resized(g, 0, -40, DragKind::resize_from("n"), (200, 200)), Geom { x: 100, y: 60, w: 400, h: 340 });
    assert_eq!(resized(g, 390, 0, DragKind::resize_from("w"), (200, 200)), Geom { x: 300, y: 100, w: 200, h: 300 }, "clamped at the minimum");
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("Default")).unwrap();
    std::fs::write(d.path().join("Default/Preferences"), r#"{"browser":{"x":1},"profile":{"content_settings":{"exceptions":{"media_stream_mic":{}}}}}"#).unwrap();
    assert!(grant_mic(d.path(), "http://127.0.0.1:7878").unwrap());
    assert!(!grant_mic(d.path(), "http://127.0.0.1:7878").unwrap(), "idempotent");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(d.path().join("Default/Preferences")).unwrap()).unwrap();
    assert_eq!(v["profile"]["content_settings"]["exceptions"]["media_stream_mic"]["http://127.0.0.1:7878,*"]["setting"], 1);
    assert_eq!(v["browser"]["x"], 1, "other preferences kept");
}

/// A string that stands for the API token: the window's command line must never hold it, nor any `token=`.
const TOKEN: &str = "5eC12e7a0000000000000000000000000000000000000000000000000000beef";

#[test]
fn the_command_line_of_the_window_holds_a_ticket_and_no_token() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    let run = Path::new("/usr/bin/systemd-run");
    for (query, systemd) in [("compact", true), ("", false), ("compact&listen=ab12", true)] {
        let a = w.command_line("/usr/bin/brave-browser", query, "session=s1", systemd, Some(run));
        let line = a.join(" ");
        assert!(!line.contains(TOKEN) && !line.contains("token="), "{line}");
        let app = a.iter().find(|x| x.starts_with("--app=")).unwrap();
        let ticket = app.split("#ticket=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(ticket.len(), 64, "{app}");
        assert!(app.starts_with("--app=http://127.0.0.1:7878/?app") && app.ends_with("&session=s1"), "{app}");
        assert!(w.tickets().redeem(ticket, std::time::Instant::now()), "the ticket opens the window, once");
        assert!(!w.tickets().redeem(ticket, std::time::Instant::now()));
        assert_eq!(a[0] == "/usr/bin/systemd-run", systemd, "{line}");
    }
    assert!(!crate::server::start_line().contains("token=") && crate::server::start_line().contains("kagent-open.sh"), "the start line prints no token");
    assert_eq!(window_url(7878, "", "t", ""), "http://127.0.0.1:7878/?app#ticket=t");
    assert_eq!(window_url(7879, "compact", "t", "view=alerts"), "http://127.0.0.1:7879/?app&compact#ticket=t&view=alerts");
}

#[test]
fn the_browser_draws_no_title_bar_of_its_own_and_the_window_asks_for_no_decorations() {
    assert_eq!(frameless::MOTIF_NO_DECORATIONS, [2, 0, 0, 0, 0], "no decorations, in every mode");
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("Default")).unwrap();
    std::fs::write(d.path().join("Default/Preferences"), r#"{"browser":{"x":1,"custom_chrome_frame":true}}"#).unwrap();
    assert!(prefer_system_frame(d.path()).unwrap());
    assert!(!prefer_system_frame(d.path()).unwrap(), "idempotent");
    assert!(grant_mic(d.path(), "http://127.0.0.1:7878").unwrap(), "the microphone grant keeps the frame preference");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(d.path().join("Default/Preferences")).unwrap()).unwrap();
    assert_eq!(v["browser"]["custom_chrome_frame"], false);
    assert_eq!(v["browser"]["x"], 1, "other preferences kept");
    let fresh = tempfile::tempdir().unwrap();
    assert!(prefer_system_frame(fresh.path()).unwrap(), "a new profile");
}

#[test]
fn the_main_window_comes_back_where_it_was_with_its_frame() {
    let client = Geom { x: 104, y: 230, w: 1192, h: 790 };
    assert_eq!(frame_geom(client, [4, 4, 30, 4]), Geom { x: 100, y: 200, w: 1200, h: 824 }, "KWin's frameGeometry includes the title bar");
    assert_eq!(frame_geom(client, [0, 0, 0, 0]), client);
    assert!(sane_full(&Geom { x: 0, y: 0, w: 560, h: 400 }) && !sane_full(&Geom { x: 0, y: 0, w: 340, h: 460 }));
    assert!(sane_compact(&Geom { x: 10, y: 10, w: 340, h: 460 }) && !sane_compact(&Geom { x: 10, y: 0, w: 390, h: 124 }));
    assert!(kwin_mode_script(Mode::Full, Place::At(Geom { x: 100, y: 200, w: 1200, h: 824 })).contains("w.frameGeometry = {x: 100, y: 200, width: 1200, height: 824}"));
}

#[test]
fn a_new_daemon_adopts_the_stored_mode() {
    let wide = Some(Geom { x: 0, y: 0, w: 1200, h: 820 });
    let narrow = Some(Geom { x: 0, y: 0, w: 600, h: 500 });
    assert_eq!(adopted_mode(Some(Mode::Full), narrow), Mode::Full, "a main window made narrow by its frame stays the main window");
    assert_eq!(adopted_mode(Some(Mode::Compact), wide), Mode::Compact);
    assert_eq!(adopted_mode(None, narrow), Mode::Compact, "no stored mode: from the size, as before");
    assert_eq!(adopted_mode(None, wide), Mode::Full);
    assert_eq!(adopted_mode(Some(Mode::Hidden), wide), Mode::Full);
    // window.json of an older daemon has the widget's place only.
    let old: Saved = serde_json::from_str(r#"{"compact":{"x":1,"y":2,"w":340,"h":460}}"#).unwrap();
    assert!(old.compact.is_some() && old.full.is_none() && old.mode.is_none());
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    w.save(|s| s.compact = Some(Geom { x: 1, y: 2, w: 340, h: 460 }));
    w.save(|s| s.mode = Some(Mode::Full));
    let back = w.saved();
    assert_eq!((back.compact.map(|g| g.w), back.mode), (Some(340), Some(Mode::Full)), "a save keeps what was stored");
}

#[test]
fn the_daemon_moves_the_widget_and_the_frameless_main_window() {
    use crate::ui::http::frame_refusal;
    assert_eq!(frame_refusal(Mode::Compact, false, "move"), None);
    assert_eq!(frame_refusal(Mode::Compact, false, "resize:nw"), None);
    assert_eq!(frame_refusal(Mode::Full, false, "move"), None, "the main window has no frame: the page's bar moves it (shell.md section 10.9)");
    assert_eq!(frame_refusal(Mode::Full, false, "resize:se"), None);
    assert_eq!(frame_refusal(Mode::Full, true, "move"), Some("the window is maximized; restore it first"));
    assert_eq!(frame_refusal(Mode::Full, true, "resize:e"), Some("the window is maximized; restore it first"));
    assert_eq!(frame_refusal(Mode::Hidden, false, "move"), Some("the window is hidden"));
    assert!(frame_refusal(Mode::Compact, false, "maximize").is_some(), "maximize is its own call, not a drag");
    assert_eq!(drag::limits(Mode::Compact), ((240, 280), 14), "the widget ends round");
    assert_eq!(drag::limits(Mode::Full), ((560, 400), 14), "the main window ends round too, never smaller than a sane stored size");
    assert!(sane_full(&Geom { x: 0, y: 0, w: drag::limits(Mode::Full).0 .0, h: drag::limits(Mode::Full).0 .1 }));
}

/// The flags of footprint.md section 8.4: exactly the plan's list, none else, and no secret in any of them.
const ALLOWED_FLAGS: [&str; 14] = [
    "--app=", "--class=", "--user-data-dir=", "--no-first-run", "--no-default-browser-check", "--autoplay-policy=no-user-gesture-required", "--window-size=",
    "--renderer-process-limit=1", "--disable-extensions", "--disable-background-networking", "--disable-component-update", "--disable-features=Translate,MediaRouter", "--disk-cache-size=20000000",
    "--user-data-dir=",
];

#[test]
fn the_browser_gets_the_plans_memory_flags_and_no_others_and_no_secret() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    let line = |flags: bool| {
        w.set_policy(lifecycle::Policy { flags, ..Default::default() });
        w.command_line("/usr/bin/brave-browser", "compact", "", false, None)
    };
    let with = line(true);
    for flag in MEMORY_FLAGS {
        assert!(with.iter().any(|a| a == flag), "{flag}");
    }
    for a in &with[1..] {
        assert!(ALLOWED_FLAGS.iter().any(|f| a.starts_with(f)), "a flag the plan does not name: {a}");
        assert!(a.starts_with("--"), "{a}");
    }
    let joined = with.join(" ");
    assert!(!joined.contains(TOKEN) && !joined.contains("token=") && !joined.contains("--remote-debugging") && !joined.contains("--no-sandbox"), "{joined}");
    assert_eq!(joined.matches("#ticket=").count(), 1, "the one-time ticket is the only credential");
    assert!(with.contains(&format!("--user-data-dir={}", d.path().join("app-profile").display())), "one profile for the window and the widget");
    let without = line(false);
    assert!(MEMORY_FLAGS.iter().all(|f| !without.contains(&f.to_string())), "windowFlags off: the old command line");
    let compact = w.command_line("/usr/bin/brave-browser", "", "", false, None);
    let profile = |a: &Vec<String>| a.iter().find(|x| x.starts_with("--user-data-dir=")).cloned();
    assert_eq!(profile(&compact), profile(&without), "the main window and the widget share the profile");
}

#[test]
fn the_window_is_closed_with_the_close_request_of_its_window_manager() {
    let s = kwin_close_script();
    assert!(s.contains(&format!(r#"String(w.resourceClass) !== "{}""#, class())) && s.contains("w.closeWindow()"), "{s}");
}

#[tokio::test(start_paused = true)]
async fn the_count_of_a_hidden_window_starts_when_it_is_hidden_and_ends_when_it_is_shown() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    assert!(w.hidden_since().is_none());
    w.note_hidden(Mode::Compact, Mode::Hidden);
    let first = w.hidden_since().expect("hidden: the count starts");
    tokio::time::sleep(Duration::from_secs(60)).await;
    w.note_hidden(Mode::Hidden, Mode::Hidden);
    assert_eq!(w.hidden_since(), Some(first), "hiding again does not restart it");
    w.note_hidden(Mode::Hidden, Mode::Full);
    assert!(w.hidden_since().is_none(), "shown: no count");
    assert_eq!(w.current_mode(), Mode::Hidden, "the mode is the daemon's, the count is only the clock");
}

#[tokio::test]
async fn going_out_of_sight_is_told_once_for_each_time_the_window_was_shown() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    w.note_hidden(Mode::Full, Mode::Hidden);
    let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = told.clone();
    w.when_out_of_sight(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    for (previous, mode, times) in [(Mode::Compact, Mode::Full, 0), (Mode::Full, Mode::Hidden, 1), (Mode::Hidden, Mode::Hidden, 1), (Mode::Hidden, Mode::Full, 1), (Mode::Full, Mode::Hidden, 2)] {
        w.note_hidden(previous, mode);
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), times, "{previous:?} to {mode:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn one_change_of_the_window_wakes_the_corner_guard_and_the_lifecycle() {
    // A `Notify` wakes one waiter: the two loops that sleep on the window each have their own (the first test of the
    // lifecycle against a real daemon found the guard taking the only wake-up).
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    w.bump();
    let guard = tokio::time::timeout(Duration::from_millis(1), w.changed().notified()).await;
    let lifecycle = tokio::time::timeout(Duration::from_millis(1), w.lifecycle_changed.notified()).await;
    assert!(guard.is_ok() && lifecycle.is_ok(), "both were told");
}

#[tokio::test(start_paused = true)]
async fn a_show_during_a_close_waits_for_the_close_to_end() {
    let d = tempfile::tempdir().unwrap();
    let w = Arc::new(AppWindows::new(d.path(), 7878));
    w.wait_closed().await; // no close running: returns at once
    w.closing.send_replace(true);
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let task = {
        let (w, done) = (w.clone(), done.clone());
        tokio::spawn(async move {
            w.wait_closed().await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
        })
    };
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "the close still runs: the show waits");
    w.closing.send_replace(false);
    task.await.unwrap();
    assert!(done.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn a_close_that_never_ends_does_not_block_a_show_for_ever() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    w.closing.send_replace(true);
    let started = tokio::time::Instant::now();
    w.wait_closed().await;
    assert_eq!(started.elapsed(), Duration::from_secs(20));
}
