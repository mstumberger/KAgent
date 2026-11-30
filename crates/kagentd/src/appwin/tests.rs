use super::*;

#[test]
fn argv_scripts_and_geometry() {
    let a = argv("/usr/bin/brave-browser", Path::new("/d/app-profile"), "http://127.0.0.1:7878/?app&compact#ticket=t", true);
    assert!(a.contains(&"--class=kagent-app".to_string()) && a.contains(&"--window-size=340,460".to_string()));
    let s = kwin_mode_script(Mode::Compact, Place::At(Geom { x: 10, y: 20, w: 340, h: 460 }));
    assert!(kwin_mode_script(Mode::Compact, Place::Default).contains("workspace.clientArea(KWin.PlacementArea"));
    assert!(s.contains(r#"String(w.resourceClass) !== "kagent-app""#) && s.contains("w.keepAbove = true") && s.contains("width: 340, height: 460"));
    assert!(kwin_mode_script(Mode::Full, Place::Keep).contains("w.keepAbove = false"));
    assert!(kwin_mode_script(Mode::Full, Place::Keep).contains("w.noBorder = true"), "frameless");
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
    assert_eq!(parse_mouse("X=4050\nY=1162\nSCREEN=0\nWINDOW=123\n"), Some((4050, 1162)));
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
