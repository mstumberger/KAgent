use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;

fn policy(secs: u64) -> Policy {
    Policy { keep_warm: false, close_after: Duration::from_secs(secs), flags: true }
}

#[tokio::test(start_paused = true)]
async fn decide_follows_the_clock_the_voice_and_the_switch() {
    let t0 = Instant::now();
    let p = policy(300);
    assert_eq!(decide(t0, None, false, &p), Decision::Nothing, "a shown window is left alone");
    assert_eq!(decide(t0 + Duration::from_secs(100), Some(t0), false, &p), Decision::Wait(Duration::from_secs(200)));
    assert_eq!(decide(t0 + Duration::from_secs(300), Some(t0), false, &p), Decision::Close);
    assert_eq!(decide(t0 + Duration::from_secs(300), Some(t0), true, &p), Decision::Wait(VOICE_RECHECK), "a voice session lives in the page");
    assert_eq!(decide(t0 + Duration::from_secs(300), Some(t0), false, &Policy { keep_warm: true, ..p }), Decision::Nothing, "keepWarm is the old behaviour");
    assert_eq!(decide(t0, Some(t0), false, &policy(0)), Decision::Close, "the default closes at once");
}

struct FakeBrowser {
    hidden: Mutex<Option<Instant>>,
    voice: AtomicBool,
    policy: Mutex<Policy>,
    alive: AtomicBool,
    closes: AtomicUsize,
    notify: Arc<Notify>,
}

impl FakeBrowser {
    fn new(p: Policy) -> Arc<Self> {
        Arc::new(Self { hidden: Mutex::new(None), voice: AtomicBool::new(false), policy: Mutex::new(p), alive: AtomicBool::new(true), closes: AtomicUsize::new(0), notify: Arc::default() })
    }
    fn hide(&self) {
        *self.hidden.lock().unwrap() = Some(Instant::now());
        self.notify.notify_one();
    }
    fn show(&self) {
        *self.hidden.lock().unwrap() = None;
        self.alive.store(true, SeqCst);
        self.notify.notify_one();
    }
}

struct H(Arc<FakeBrowser>);

impl Host for H {
    fn hidden_since(&self) -> Option<Instant> {
        *self.0.hidden.lock().unwrap()
    }
    fn voice_active(&self) -> bool {
        self.0.voice.load(SeqCst)
    }
    fn policy(&self) -> Policy {
        *self.0.policy.lock().unwrap()
    }
    fn running(&self) -> Fut<bool> {
        let alive = self.0.alive.load(SeqCst);
        Box::pin(async move { alive })
    }
    fn close_browser(&self) -> Fut<()> {
        self.0.closes.fetch_add(1, SeqCst);
        self.0.alive.store(false, SeqCst);
        *self.0.hidden.lock().unwrap() = None;
        Box::pin(async {})
    }
    fn changed(&self) -> Arc<Notify> {
        self.0.notify.clone()
    }
}

async fn spawn(f: &Arc<FakeBrowser>) -> tokio::task::JoinHandle<()> {
    let f2 = f.clone();
    let task = tokio::spawn(async move { run(&H(f2)).await });
    tokio::time::sleep(Duration::from_millis(10)).await;
    task
}

#[tokio::test(start_paused = true)]
async fn a_hidden_window_is_closed_after_the_delay_and_again_after_the_next_hide() {
    let f = FakeBrowser::new(policy(300));
    let task = spawn(&f).await;
    f.hide();
    tokio::time::sleep(Duration::from_secs(299)).await;
    assert_eq!(f.closes.load(SeqCst), 0, "not before the delay");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!((f.closes.load(SeqCst), f.alive.load(SeqCst)), (1, false), "its processes end");
    tokio::time::sleep(Duration::from_secs(3000)).await;
    assert_eq!(f.closes.load(SeqCst), 1, "closed once, no timer runs while it is closed");
    f.show();
    tokio::time::sleep(Duration::from_secs(1000)).await;
    assert_eq!(f.closes.load(SeqCst), 1, "a shown window is never closed");
    f.hide();
    tokio::time::sleep(Duration::from_secs(301)).await;
    assert_eq!(f.closes.load(SeqCst), 2, "hidden again: closed again");
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn showing_the_window_before_the_delay_cancels_the_close() {
    let f = FakeBrowser::new(policy(300));
    let task = spawn(&f).await;
    f.hide();
    tokio::time::sleep(Duration::from_secs(200)).await;
    f.show();
    tokio::time::sleep(Duration::from_secs(1000)).await;
    assert_eq!(f.closes.load(SeqCst), 0);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_live_voice_session_keeps_the_window_until_it_ends_and_keep_warm_keeps_it_always() {
    let f = FakeBrowser::new(policy(0));
    f.voice.store(true, SeqCst);
    let task = spawn(&f).await;
    f.hide();
    tokio::time::sleep(Duration::from_secs(100)).await;
    assert_eq!(f.closes.load(SeqCst), 0, "voice is the page's: the window stays");
    f.voice.store(false, SeqCst);
    tokio::time::sleep(VOICE_RECHECK + Duration::from_secs(1)).await;
    assert_eq!(f.closes.load(SeqCst), 1, "closed when the session ended");
    task.abort();

    let g = FakeBrowser::new(Policy { keep_warm: true, ..policy(0) });
    let task = spawn(&g).await;
    g.hide();
    tokio::time::sleep(Duration::from_secs(10_000)).await;
    assert_eq!((g.closes.load(SeqCst), g.alive.load(SeqCst)), (0, true), "windowKeepWarm: the browser lives on hidden");
    task.abort();
}
