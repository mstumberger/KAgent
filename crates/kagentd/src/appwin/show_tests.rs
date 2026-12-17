use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

fn clock() -> Instant {
    tokio::time::Instant::now().into_std()
}

#[tokio::test(start_paused = true)]
async fn the_page_says_ready_and_the_window_is_shown_once() {
    let gate = Arc::new(Mutex::new(Gate::default()));
    let wake = Arc::new(Notify::new());
    let shown = Arc::new(AtomicUsize::new(0));
    {
        let mut g = gate.lock().unwrap();
        g.hold();
        g.seen(clock());
    }
    let task = {
        let (gate, wake, shown) = (gate.clone(), wake.clone(), shown.clone());
        tokio::spawn(async move {
            run_gate(&gate, &wake, clock, || async { shown.fetch_add(1, SeqCst); }).await;
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(shown.load(SeqCst), 0, "not before the page is ready");
    gate.lock().unwrap().ready_layout(None);
    wake.notify_one();
    task.await.unwrap();
    assert_eq!(shown.load(SeqCst), 1);
    assert!(!gate.lock().unwrap().is_held());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_never_says_ready_is_shown_after_three_seconds() {
    let gate = Arc::new(Mutex::new(Gate::default()));
    let wake = Arc::new(Notify::new());
    let shown = Arc::new(AtomicUsize::new(0));
    gate.lock().unwrap().hold();
    let started = tokio::time::Instant::now();
    let task = {
        let (gate, wake, shown) = (gate.clone(), wake.clone(), shown.clone());
        tokio::spawn(async move {
            run_gate(&gate, &wake, clock, || async { shown.fetch_add(1, SeqCst); }).await;
        })
    };
    // The window is not seen yet: no timeout runs.
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(shown.load(SeqCst), 0, "a browser that is slow to map is not shown early");
    gate.lock().unwrap().seen(clock());
    wake.notify_one();
    let seen_at = tokio::time::Instant::now();
    task.await.unwrap();
    assert_eq!(shown.load(SeqCst), 1);
    assert!(tokio::time::Instant::now() - seen_at >= Duration::from_secs(3) && started.elapsed() >= Duration::from_secs(23));
}

#[tokio::test(start_paused = true)]
async fn nothing_held_returns_at_once_and_shows_nothing() {
    let gate = Mutex::new(Gate::default());
    let wake = Notify::new();
    let shown = AtomicUsize::new(0);
    run_gate(&gate, &wake, clock, || async { shown.fetch_add(1, SeqCst); }).await;
    assert_eq!(shown.load(SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn the_route_tells_whether_a_window_was_held_and_changes_nothing_else() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    assert!(!w.page_ready(), "nothing held: nothing happens");
    assert!(!w.gate.lock().unwrap().is_held());
    w.gate.lock().unwrap().hold();
    assert!(w.page_ready());
    assert_eq!(w.current_mode(), crate::appwin::Mode::Hidden, "the mode is not touched");
}

#[tokio::test]
async fn the_ready_route_needs_the_token_and_changes_only_the_hold() {
    use axum::{extract::State, routing::post, Router};
    let d = tempfile::tempdir().unwrap();
    let shown = Arc::new(Mutex::new(Vec::<bool>::new()));
    let mut w = AppWindows::new(d.path(), 7878);
    // Never the owner's KWin: a recorder takes the place of the script.
    let rec = shown.clone();
    w.visibility = Box::new(move |v| {
        rec.lock().unwrap().push(v);
        Box::pin(async {})
    });
    let w = Arc::new(w);
    w.gate.lock().unwrap().hold();
    let routes: Router<Arc<AppWindows>> = Router::new().route("/ui/ready", post(|State(w): State<Arc<AppWindows>>| async move { crate::ui::http::ready_for(&w, None) }));
    let app = crate::server::guard_api(routes, Arc::new("tok".to_string())).with_state(w.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("http://{addr}/ui/ready");
    let http = reqwest::Client::new();
    assert_eq!(http.post(&url).send().await.unwrap().status(), 401, "no token: refused");
    assert_eq!(http.post(&url).bearer_auth("wrong").send().await.unwrap().status(), 401);
    assert!(w.gate.lock().unwrap().step(Instant::now()) != Step::Show, "a refused call released nothing");
    let r = http.post(&url).bearer_auth("tok").send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<serde_json::Value>().await.unwrap(), serde_json::json!({"ok": true}));
    for _ in 0..50 {
        if !shown.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*shown.lock().unwrap(), [true], "with the token the hold is released: the window is made visible, once, and nothing else is asked");
    assert!(!w.gate.lock().unwrap().is_held());
    assert_eq!(w.current_mode(), crate::appwin::Mode::Hidden);
}
