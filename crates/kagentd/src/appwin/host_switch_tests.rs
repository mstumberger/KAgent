use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::protocol::AgentEvent;

use super::*;
use crate::appwin::lifecycle::Policy;
use crate::appwin::tauri_host::{Chosen, BINARY};

/// A stand-in host: it exits at once (`quick`) or runs until its input ends.
fn stand_in(dir: &Path, quick: bool) -> std::path::PathBuf {
    let host = dir.join(BINARY);
    kagent_core::testkit::write_program(&host, if quick { "#!/bin/sh\nexit 3\n" } else { "#!/bin/sh\ncat > /dev/null\n" });
    host
}

fn window(dir: &Path) -> (Arc<AppWindows>, tokio::sync::broadcast::Receiver<AgentEvent>) {
    let w = Arc::new(AppWindows::new(dir, 7878));
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    w.watch_host();
    w.set_notices(tx);
    w.set_policy(Policy { host: WindowHost::Tauri, ..Policy::default() });
    (w, rx)
}

async fn gone(w: &AppWindows) {
    for _ in 0..200 {
        if !w.tauri_running() && w.current_mode() == Mode::Hidden {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the host did not end");
}

fn toasts(rx: &mut tokio::sync::broadcast::Receiver<AgentEvent>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let AgentEvent::Notice { text, .. } = ev {
            out.push(text);
        }
    }
    out
}

/// The way back: a host that exits at once, twice. The second end opens the browser, says so ONCE and leaves the setting alone.
#[tokio::test]
async fn a_host_that_ends_twice_at_its_start_gives_the_window_to_the_browser_once() {
    let d = tempfile::tempdir().unwrap();
    let host = stand_in(d.path(), true);
    let (w, mut rx) = window(d.path());
    *w.mode.lock().unwrap() = Mode::Full;
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    gone(&w).await;
    assert!(toasts(&mut rx).is_empty(), "one quick end says nothing");
    assert!(!w.host_status().await.fell_back);
    assert_eq!(w.browser_launches.load(Ordering::SeqCst), 0);
    *w.mode.lock().unwrap() = Mode::Full;
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    for _ in 0..200 {
        if w.browser_launches.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(w.browser_launches.load(Ordering::SeqCst), 1, "the second end opened the browser window in the mode that was wanted");
    assert_eq!(toasts(&mut rx), [FALLBACK_TOAST], "one toast");
    let st = w.host_status().await;
    assert!(st.fell_back);
    assert_eq!(st.setting, WindowHost::Tauri, "the setting is left as it is");
    assert_eq!(w.policy().host, WindowHost::Tauri);
    assert_eq!(w.chosen_host(), Chosen::Browser, "every window opens in the browser while it is in force");
    // A third end of a host started by hand does not say it again.
    *w.mode.lock().unwrap() = Mode::Hidden;
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    gone(&w).await;
    assert!(toasts(&mut rx).is_empty(), "said once");
    // The owner's button ends it; so does a new choice of the setting.
    assert_eq!(w.prepare_switch().await, None, "no window was open: it applies at the next opening");
    assert!(!w.host_status().await.fell_back);
}

/// A writer whose reader is gone (or broken another way): the order "the host ended before it took its address" made deterministic.
struct Failing(std::io::ErrorKind);
impl tokio::io::AsyncWrite for Failing {
    fn poll_write(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Err(self.0.into()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// A host that is gone before it takes its address is an end at its start (the same as one that exits after reading), not a failed start.
#[tokio::test]
async fn a_host_gone_before_it_takes_its_address_is_an_end_not_an_error() {
    assert_eq!(crate::appwin::tauri_host::give_address(&mut Failing(std::io::ErrorKind::BrokenPipe), "line").await, Ok(()));
    let other = crate::appwin::tauri_host::give_address(&mut Failing(std::io::ErrorKind::PermissionDenied), "secret-ticket").await.unwrap_err();
    assert!(other.contains("did not take its address"), "{other}");
    assert!(!other.contains("secret-ticket"), "the line is never quoted");
}

/// The other order, deterministic: the host reads its line and then ends. Twice: the browser gets the window once.
#[tokio::test]
async fn a_host_that_reads_its_address_and_ends_gives_the_window_to_the_browser_once() {
    let d = tempfile::tempdir().unwrap();
    let host = d.path().join(BINARY);
    kagent_core::testkit::write_program(&host, "#!/bin/sh\nread line\nexit 3\n");
    let (w, mut rx) = window(d.path());
    for _ in 0..2 {
        *w.mode.lock().unwrap() = Mode::Full;
        w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
        gone(&w).await;
    }
    for _ in 0..200 {
        if w.browser_launches.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(w.browser_launches.load(Ordering::SeqCst), 1);
    assert_eq!(toasts(&mut rx), [FALLBACK_TOAST]);
    assert!(w.host_status().await.fell_back);
}

#[tokio::test]
async fn a_new_choice_of_the_setting_ends_the_way_back() {
    let d = tempfile::tempdir().unwrap();
    let host = stand_in(d.path(), true);
    let (w, _rx) = window(d.path());
    for _ in 0..2 {
        *w.mode.lock().unwrap() = Mode::Hidden;
        w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
        gone(&w).await;
    }
    assert!(w.host_status().await.fell_back);
    w.set_policy(Policy { host: WindowHost::Tauri, keep_warm: true, ..Policy::default() });
    assert!(w.host_status().await.fell_back, "another key of the section is not a new choice");
    w.set_policy(Policy { host: WindowHost::Browser, ..Policy::default() });
    w.set_policy(Policy { host: WindowHost::Tauri, ..Policy::default() });
    assert!(!w.host_status().await.fell_back, "a new choice is a new try");
}

/// A host the daemon asked to quit is not a failed start, however soon it ends.
#[tokio::test]
async fn a_quit_the_daemon_asked_for_is_no_failure() {
    let d = tempfile::tempdir().unwrap();
    let good = stand_in(d.path(), false);
    let (w, mut rx) = window(d.path());
    for _ in 0..3 {
        *w.mode.lock().unwrap() = Mode::Full;
        w.launch_tauri(&good, Mode::Full, "resume", "", false, None).await.unwrap();
        w.close_browser().await;
        gone(&w).await;
    }
    assert!(!w.host_status().await.fell_back);
    assert!(toasts(&mut rx).is_empty());
    assert_eq!(w.browser_launches.load(Ordering::SeqCst), 0);
}

/// What the screen reads: the setting, whether the program is installed, what hosts the window, the way back, the command.
#[tokio::test]
async fn the_status_names_the_setting_the_install_and_the_command() {
    let d = tempfile::tempdir().unwrap();
    let (w, _rx) = window(d.path());
    let v = serde_json::to_value(w.host_status().await).unwrap();
    assert_eq!(v["setting"], "tauri");
    assert_eq!(v["using"], "none");
    assert_eq!(v["fellBack"], false);
    assert_eq!(v["build"], BUILD);
    assert!(v["build"].as_str().unwrap().contains("cargo build --release --manifest-path window/Cargo.toml"));
    assert!(v["notKnown"].as_str().unwrap().starts_with("Not known yet"));
    assert!(v["installed"].is_boolean());
    let browser = AppWindows::new(d.path(), 7878);
    assert_eq!(serde_json::to_value(browser.host_status().await).unwrap()["setting"], "browser", "the browser is the default");
    let host = stand_in(d.path(), false);
    w.launch_tauri(&host, Mode::Full, "resume", "", false, None).await.unwrap();
    assert_eq!(w.host_status().await.using, "tauri");
    w.close();
}

/// The installer links the host into `~/.local/bin`: the daemon finds it there when it is neither beside it nor on its PATH.
#[test]
fn the_host_is_found_in_the_local_bin_of_the_owner() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(super::super::tauri_host::find(None, |_| None, Some(home.path())), None);
    std::fs::create_dir_all(home.path().join(".local/bin")).unwrap();
    std::fs::write(home.path().join(".local/bin").join(BINARY), "").unwrap();
    assert_eq!(super::super::tauri_host::find(None, |_| None, Some(home.path())), Some(home.path().join(".local/bin").join(BINARY)));
}

/// Two quick switches are one after the other: the second reads the layout the window has AFTER the first (else it takes a change for none
/// and the window resizes in the open).
#[tokio::test]
async fn two_switches_never_run_at_the_same_time() {
    let d = tempfile::tempdir().unwrap();
    let w = Arc::new(AppWindows::new(d.path(), 7878));
    let inside = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let worst = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mut tasks = Vec::new();
    for _ in 0..6 {
        let (w, inside, worst) = (w.clone(), inside.clone(), worst.clone());
        tasks.push(tokio::spawn(async move {
            let _g = w.switching().await;
            let n = inside.fetch_add(1, Ordering::SeqCst) + 1;
            worst.fetch_max(n, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            inside.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(worst.load(Ordering::SeqCst), 1);
}

/// The card says what was measured on Wayland (docs/specs/shell.md section 10.15), not that Wayland is unsupported.
#[test]
fn the_card_says_what_is_not_known_on_wayland() {
    assert!(NOT_KNOWN.contains("On Wayland hide and show were checked in a nested compositor only"), "{NOT_KNOWN}");
    assert!(NOT_KNOWN.contains("the widget is not kept above other windows"), "{NOT_KNOWN}");
    assert!(!NOT_KNOWN.contains("not supported"), "{NOT_KNOWN}");
}
