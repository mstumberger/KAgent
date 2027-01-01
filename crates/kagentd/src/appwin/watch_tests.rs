use super::*;
use crate::appwin::Geom;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::Duration;

const PLACE: Place = Place::At(Geom { x: 10, y: 20, w: 340, h: 460 });

#[test]
fn the_script_connects_the_signal_and_matches_class_and_role() {
    for mode in [Mode::Compact, Mode::Full] {
        let s = kwin_watch_script(mode, PLACE, false);
        assert!(s.contains("workspace.windowAdded.connect(kagentPut);"), "{s}");
        assert!(s.contains(&format!(r#"String(w.resourceClass) === "{}" && String(w.windowRole) === "pop-up""#, crate::appwin::class())), "class AND role: {s}");
        assert!(s.contains("if (!kagentMine(w)) return;"), "a normal Brave window of the profile is never touched");
        assert!(s.contains("for (var i = 0; i < list.length; i++) kagentPut(list[i]);"), "a window that already exists is handled too");
        assert!(s.contains("w.frameGeometry = {x: 10, y: 20, width: 340, height: 460};"), "{s}");
        assert!(!s.contains("opacity"), "no hold: no opacity");
    }
    let compact = kwin_watch_script(Mode::Compact, Place::Keep, false);
    for p in ["w.noBorder = true;", "w.keepAbove = true;", "w.onAllDesktops = true;", "w.skipTaskbar = true;", "w.skipPager = true;"] {
        assert!(compact.contains(p), "{p}");
    }
    assert!(!compact.contains("w.frameGeometry ="), "no place asked: none set");
    let full = kwin_watch_script(Mode::Full, Place::Default, false);
    assert!(full.contains("w.noBorder = true;") && full.contains("w.keepAbove = false;") && full.contains("workspace.clientArea(KWin.PlacementArea"), "{full}");
    assert!(!full.contains("noBorder = false"), "no system frame in any mode (shell.md section 10.9)");
    assert!(kwin_watch_script(Mode::Hidden, Place::Keep, false).contains("w.minimized = true;"));
    assert!(kwin_watch_script(Mode::Compact, Place::Keep, true).contains("w.opacity = 0;"), "hold: the window is mapped invisible");
}

#[test]
fn the_script_is_made_of_fixed_text_and_numbers_only() {
    // Nothing a page or a model controls goes in: the three inputs are an enum, an enum of numbers and a bool.
    let s = kwin_watch_script(Mode::Compact, Place::At(Geom { x: -5, y: 7, w: 340, h: 460 }), true);
    assert!(s.contains("x: -5, y: 7"), "{s}");
    let allowed = |c: char| c.is_ascii_alphanumeric() || " \n.;(){}[]=!<>+-*/,:\"_&|".contains(c);
    assert!(s.chars().all(allowed), "an unexpected character in the script: {s}");
    assert!(!s.contains("caption") && !s.contains("http") && !s.contains("ticket"));
}

#[test]
fn the_script_keeps_the_border_off_after_every_change_of_the_window() {
    for mode in [Mode::Compact, Mode::Full] {
        let s = kwin_watch_script(mode, Place::Keep, false);
        assert!(s.contains("function kagentKeep(w) { if (!w.noBorder) w.noBorder = true; }"), "{s}");
        for sig in ["activeChanged", "frameGeometryChanged", "clientGeometryChanged", "maximizedChanged"] {
            assert!(s.contains(&format!("w.{sig}.connect(function () {{ kagentKeep(w); }});")), "{sig}: {s}");
        }
        assert!(!s.contains("decorationChanged"), "never inside KWin's own making of the decoration");
        // The signals are connected inside kagentPut, after the class and role test: only KAgent's window is kept.
        let put = s.find("function kagentPut").unwrap();
        assert!(s.find("activeChanged").unwrap() > s[put..].find("if (!kagentMine(w)) return;").unwrap() + put);
    }
}

#[test]
fn the_opacity_script_shows_and_hides_only_the_app_window() {
    let on = kwin_opacity_script(true);
    let off = kwin_opacity_script(false);
    assert!(on.contains("w.opacity = 1;") && off.contains("w.opacity = 0;"));
    assert!(on.contains("if (kagentMine(w))") && on.contains(r#"String(w.windowRole) === "pop-up""#), "{on}");
}

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    loads: AtomicBool,
}

impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self { loads: AtomicBool::new(true), ..Default::default() })
    }
    fn log(&self, s: &str) {
        self.log.lock().unwrap().push(s.to_string());
    }
    fn seen(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Kwin for Fake {
    type Handle = u32;
    fn load(&self, script: String) -> Fut<Option<u32>> {
        let ok = self.loads.load(SeqCst);
        self.log(&format!("load {}", script.contains("windowAdded")));
        Box::pin(async move { ok.then_some(7) })
    }
    fn unload(&self, h: u32) -> Fut<()> {
        self.log(&format!("unload {h}"));
        Box::pin(async {})
    }
}

async fn run(host: &Arc<Fake>, spawn_ok: bool) -> (Result<(), String>, Option<u32>) {
    let h = host.clone();
    let spawn = async move {
        h.log("spawn");
        if spawn_ok { Ok(()) } else { Err("no browser".to_string()) }
    };
    watched_spawn(host.clone(), "windowAdded".into(), spawn).await
}

#[tokio::test(start_paused = true)]
async fn the_script_is_loaded_before_the_spawn_and_stays_loaded_for_the_life_of_the_window() {
    let host = Fake::new();
    let (r, kept) = run(&host, true).await;
    r.unwrap();
    assert_eq!(kept, Some(7), "the caller keeps the script");
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(host.seen(), ["load true", "spawn"], "loaded first, and never unloaded by the watch: a late window, a focus change or a resize minutes later is still covered");
}

#[tokio::test(start_paused = true)]
async fn a_failed_spawn_unloads_the_script_at_once_and_a_failed_load_changes_nothing() {
    let host = Fake::new();
    let (r, kept) = run(&host, false).await;
    assert_eq!((r, kept), (Err("no browser".into()), None));
    assert_eq!(host.seen(), ["load true", "spawn", "unload 7"]);
    let host = Fake::new();
    host.loads.store(false, SeqCst);
    let (r, kept) = run(&host, true).await;
    assert_eq!((r, kept), (Ok(()), None));
    assert_eq!(host.seen(), ["load true", "spawn"], "KWin took no script: the spawn runs alone, nothing to unload");
}

#[tokio::test(start_paused = true)]
async fn a_mode_script_goes_on_at_once_and_is_unloaded_after_its_margin() {
    let host = Fake::new();
    assert!(run_now(host.clone(), "w.noBorder = true;".into()).await);
    assert_eq!(host.seen(), ["load false"], "the caller goes on as soon as KWin ran the script: no 300 ms wait before the layout");
    tokio::time::sleep(Duration::from_millis(299)).await;
    assert_eq!(host.seen().len(), 1);
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(host.seen(), ["load false", "unload 7"]);
    let host = Fake::new();
    host.loads.store(false, SeqCst);
    assert!(!run_now(host.clone(), String::new()).await, "KWin took no script");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(host.seen(), ["load false"], "nothing to unload");
}

#[tokio::test]
async fn a_test_never_loads_a_script_into_the_desktop() {
    assert!(Live.load(kwin_watch_script(Mode::Compact, Place::Keep, false)).await.is_none());
}

#[tokio::test]
async fn closing_the_window_drops_its_script_and_a_new_launch_replaces_the_old_one() {
    let d = tempfile::tempdir().unwrap();
    let w = crate::appwin::AppWindows::new(d.path(), 7878);
    assert!(w.keeper.lock().unwrap().is_none());
    w.keep_script(None);
    w.close();
    assert!(w.keeper.lock().unwrap().is_none(), "nothing kept, nothing to unload");
}

#[test]
fn no_script_of_the_window_keeps_a_kwin6_name_on_kwin5() {
    use crate::appwin::{layout, maximize};
    let mut scripts = vec![layout::kwin_close_script(), maximize::kwin_maximize_script(true), kwin_opacity_script(true)];
    for mode in [Mode::Compact, Mode::Full, Mode::Hidden] {
        scripts.push(layout::kwin_mode_script(mode, Place::Default));
        scripts.push(kwin_watch_script(mode, Place::Default, true));
    }
    for s in scripts.iter().map(|s| kagent_core::tools::kwin::for_kwin5(s)) {
        for six in ["windowList", "windowAdded", "activeWindow", "w.maximizedChanged"] {
            assert!(!s.contains(six), "{six} is not in KWin 5: {s}");
        }
        assert!(s.contains("workspace.clientList()"), "{s}");
    }
}
