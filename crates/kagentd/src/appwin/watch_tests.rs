use super::*;
use crate::appwin::Geom;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

const PLACE: Place = Place::At(Geom { x: 10, y: 20, w: 340, h: 460 });

#[test]
fn the_script_connects_the_signal_and_matches_class_and_role() {
    for mode in [Mode::Compact, Mode::Full] {
        let s = kwin_watch_script(mode, PLACE, false);
        assert!(s.contains("workspace.windowAdded.connect(kagentPut);"), "{s}");
        assert!(s.contains(r#"String(w.resourceClass) === "kagent-app" && String(w.windowRole) === "pop-up""#), "class AND role: {s}");
        assert!(s.contains("if (!kagentMine(w)) return;"), "a normal Brave window of the profile is never touched");
        assert!(s.contains("for (var i = 0; i < list.length; i++) kagentPut(list[i]);"), "a window that already exists is handled too");
        assert!(s.contains("w.frameGeometry = {x: 10, y: 20, width: 340, height: 460};"), "{s}");
        assert!(!s.contains("opacity"), "no hold: no opacity");
    }
    let compact = kwin_watch_script(Mode::Compact, Place::Keep, false);
    for p in ["w.noBorder = true;", "w.keepAbove = true;", "w.onAllDesktops = true;", "w.skipTaskbar = true;", "w.skipPager = true;"] {
        assert!(compact.contains(p), "{p}");
    }
    assert!(!compact.contains("frameGeometry"), "no place asked: none set");
    let full = kwin_watch_script(Mode::Full, Place::Default, false);
    assert!(full.contains("w.noBorder = false;") && full.contains("w.keepAbove = false;") && full.contains("workspace.clientArea(KWin.PlacementArea"), "{full}");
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
fn the_opacity_script_shows_and_hides_only_the_app_window() {
    let on = kwin_opacity_script(true);
    let off = kwin_opacity_script(false);
    assert!(on.contains("w.opacity = 1;") && off.contains("w.opacity = 0;"));
    assert!(on.contains("if (kagentMine(w))") && on.contains(r#"String(w.windowRole) === "pop-up""#), "{on}");
}

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    /// Polls before the window exists.
    appears_after: Mutex<u32>,
    never: AtomicBool,
    loads: AtomicBool,
}

impl Fake {
    fn new(polls: u32) -> Arc<Self> {
        Arc::new(Self { appears_after: Mutex::new(polls), loads: AtomicBool::new(true), ..Default::default() })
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
    fn window_present(&self) -> Fut<bool> {
        let mut n = self.appears_after.lock().unwrap();
        let present = !self.never.load(SeqCst) && *n == 0;
        *n = n.saturating_sub(1);
        Box::pin(async move { present })
    }
}

async fn run(host: &Arc<Fake>, spawn_ok: bool) -> Result<(), String> {
    let h = host.clone();
    let spawn = async move {
        h.log("spawn");
        if spawn_ok { Ok(()) } else { Err("no browser".to_string()) }
    };
    watched_spawn(host.clone(), "windowAdded".into(), spawn, POLL, LIMIT).await
}

#[tokio::test(start_paused = true)]
async fn the_script_is_loaded_before_the_spawn_and_unloaded_when_the_window_is_in_place() {
    let host = Fake::new(2);
    run(&host, true).await.unwrap();
    assert_eq!(host.seen(), ["load true", "spawn"], "loaded first, the spawn returns at once, the unload waits for the window");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(host.seen(), ["load true", "spawn", "unload 7"]);
}

#[tokio::test(start_paused = true)]
async fn a_window_that_maps_late_is_still_covered() {
    // The window appears after 20 s (the old poll gave up at 6 s and nothing ran again): the script is still loaded then.
    let host = Fake::new(80);
    run(&host, true).await.unwrap();
    tokio::time::sleep(Duration::from_secs(19)).await;
    assert_eq!(host.seen(), ["load true", "spawn"], "still loaded at 19 s");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(host.seen(), ["load true", "spawn", "unload 7"], "unloaded once the window was there");
}

#[tokio::test(start_paused = true)]
async fn without_a_window_the_script_is_unloaded_after_30_seconds() {
    let host = Fake::new(0);
    host.never.store(true, SeqCst);
    run(&host, true).await.unwrap();
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert_eq!(host.seen().len(), 2, "loaded at 29 s");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(host.seen(), ["load true", "spawn", "unload 7"]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_spawn_unloads_the_script_at_once_and_a_failed_load_changes_nothing() {
    let host = Fake::new(0);
    assert_eq!(run(&host, false).await, Err("no browser".into()));
    assert_eq!(host.seen(), ["load true", "spawn", "unload 7"]);
    let host = Fake::new(0);
    host.loads.store(false, SeqCst);
    run(&host, true).await.unwrap();
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert_eq!(host.seen(), ["load true", "spawn"], "KWin took no script: the spawn runs alone, nothing to unload");
}
