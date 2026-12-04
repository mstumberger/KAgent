use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;

struct Fake {
    mode: Mutex<Mode>,
    id: Mutex<Option<String>>,
    looks: AtomicUsize,
    notify: Arc<Notify>,
}

impl Fake {
    fn new(mode: Mode, id: Option<&str>) -> Arc<Self> {
        Arc::new(Self { mode: Mutex::new(mode), id: Mutex::new(id.map(str::to_string)), looks: AtomicUsize::new(0), notify: Arc::default() })
    }
}

struct Handle(Arc<Fake>);

impl Windows for Handle {
    fn mode(&self) -> Mode {
        *self.0.mode.lock().unwrap()
    }
    fn known_id(&self) -> Option<String> {
        self.0.id.lock().unwrap().clone()
    }
    fn look(&self) -> Fut<Option<String>> {
        self.0.looks.fetch_add(1, SeqCst);
        Box::pin(async { None })
    }
    fn forget(&self) {
        *self.0.id.lock().unwrap() = None;
    }
    fn changed(&self) -> Arc<Notify> {
        self.0.notify.clone()
    }
}

/// Run the loop on the fake for `secs` seconds of simulated time; returns how many times `step` ran.
async fn run_for(f: &Arc<Fake>, secs: u64) -> usize {
    let steps = Arc::new(AtomicUsize::new(0));
    let (f2, s2) = (f.clone(), steps.clone());
    let task = tokio::spawn(async move {
        run(&Handle(f2), move |_, _| {
            s2.fetch_add(1, SeqCst);
            Box::pin(async { Some(()) })
        })
        .await
    });
    tokio::time::sleep(Duration::from_secs(secs)).await;
    task.abort();
    steps.load(SeqCst)
}

#[tokio::test(start_paused = true)]
async fn with_no_window_a_minute_of_the_loop_makes_no_lookup() {
    // The old loop asked once a second: 60 scans.
    for mode in [Mode::Hidden, Mode::Full] {
        let f = Fake::new(mode, None);
        assert_eq!(run_for(&f, 60).await, 0);
        assert_eq!(f.looks.load(SeqCst), 0, "{mode:?}: no scan while there is nothing to guard");
    }
}

#[tokio::test(start_paused = true)]
async fn a_widget_that_is_not_found_is_looked_for_with_a_backoff_that_ends() {
    let f = Fake::new(Mode::Compact, None);
    run_for(&f, 600).await;
    assert_eq!(f.looks.load(SeqCst), BACKOFF.len(), "five scans, then it waits to be told");
}

#[tokio::test(start_paused = true)]
async fn a_change_wakes_the_loop_and_it_looks_again() {
    let f = Fake::new(Mode::Hidden, None);
    let f2 = f.clone();
    let task = tokio::spawn(async move { run(&Handle(f2), |_, _| Box::pin(async { Some(()) })).await });
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(f.looks.load(SeqCst), 0);
    *f.mode.lock().unwrap() = Mode::Compact;
    f.notify.notify_one();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(f.looks.load(SeqCst), 1, "the widget was started: one scan at once");
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn the_widget_is_checked_once_a_second_and_the_main_window_once_per_change() {
    let w = Fake::new(Mode::Compact, Some("0x1"));
    let n = run_for(&w, 10).await;
    assert!((10..=11).contains(&n), "{n} checks in 10 s of widget");
    let m = Fake::new(Mode::Full, Some("0x1"));
    assert_eq!(run_for(&m, 600).await, 1, "the main window: one check (a leftover mask is cleared), then nothing");
}
