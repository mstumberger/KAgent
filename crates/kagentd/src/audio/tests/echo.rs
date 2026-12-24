//! The echo-cancellation module of the session against a fake `pactl`, moved from tests.rs.

use super::*;

/// A fake `pactl`: it logs every call, and answers from files in its folder.
fn fake_pactl(d: &Path) {
    write_program(
        d.join("pactl"),
        "#!/bin/sh\nd=$(dirname \"$0\")\necho \"$*\" >> \"$d/pactl.log\"\ncase \"$1\" in\n  load-module) if [ -f \"$d/load.fail\" ]; then echo 'Failure: Module initialization failed' >&2; exit 1; fi; echo 42 ;;\n  list) cat \"$d/$2-$3.txt\" 2>/dev/null ;;\nesac\nexit 0\n",
    );
}

fn calls(d: &Path) -> Vec<String> {
    read(d.join("pactl.log")).lines().map(String::from).collect()
}

fn with_nodes(d: &Path) {
    std::fs::write(d.join("short-sources.txt"), "7\tkagent_aec_source\tPipeWire\ts16le\tRUNNING\n").unwrap();
    std::fs::write(d.join("short-sinks.txt"), "8\tkagent_aec_sink\tPipeWire\ts16le\tRUNNING\n").unwrap();
}

#[tokio::test]
async fn the_module_is_loaded_for_the_session_and_unloaded_by_its_index() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    with_nodes(d.path());
    let (aec, echo) = super::super::aec::begin(Some(&d.path().join("pactl")), true, "mic.1", "").await;
    assert_eq!(echo, super::super::aec::Echo::Cancelled);
    assert_eq!(aec.as_ref().unwrap().index(), 42);
    assert_eq!(calls(d.path())[0], "load-module module-echo-cancel aec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink source_master=mic.1");
    aec.unwrap().unload().await;
    assert_eq!(calls(d.path()).last().unwrap(), "unload-module 42");
    assert_eq!(calls(d.path()).iter().filter(|c| c.starts_with("unload-module")).count(), 1, "unloaded once, not again by the drop");
}

#[tokio::test]
async fn without_the_module_the_session_is_half_duplex_and_says_why() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    let (a, off) = super::super::aec::begin(Some(&d.path().join("pactl")), false, "", "").await;
    assert!(a.is_none() && matches!(&off, super::super::aec::Echo::HalfDuplex { why } if why.contains("turned off")));
    assert!(calls(d.path()).is_empty(), "turned off: pactl is not run");
    let (a, none) = super::super::aec::begin(None, true, "", "").await;
    assert!(a.is_none() && matches!(&none, super::super::aec::Echo::HalfDuplex { why } if why.contains("not installed")));
    std::fs::write(d.path().join("load.fail"), "").unwrap();
    let (a, failed) = super::super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    assert!(a.is_none());
    assert!(matches!(&failed, super::super::aec::Echo::HalfDuplex { why } if why == "Failure: Module initialization failed"), "{failed:?}");
    assert!(failed.sentence().contains("barge-in is off, headphones recommended"));
}

#[tokio::test]
async fn nodes_that_do_not_appear_unload_the_module_and_half_duplex_follows() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    let (aec, echo) = super::super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    assert!(aec.is_none() && matches!(echo, super::super::aec::Echo::HalfDuplex { .. }));
    for _ in 0..100 {
        if calls(d.path()).last().is_some_and(|c| c == "unload-module 42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let c = calls(d.path());
    assert!(c.first().unwrap().starts_with("load-module") && c.last().unwrap() == "unload-module 42", "{c:?}");
}

#[tokio::test]
async fn the_module_is_unloaded_when_the_session_task_panics() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    with_nodes(d.path());
    let (aec, _) = super::super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    let task = tokio::spawn(async move {
        let _held = aec;
        panic!("the session failed");
    });
    assert!(task.await.unwrap_err().is_panic());
    // The unload runs on a thread of its own: wait for it.
    for _ in 0..100 {
        if calls(d.path()).last().is_some_and(|c| c == "unload-module 42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(calls(d.path()).last().unwrap(), "unload-module 42", "Drop unloaded it");
}

#[tokio::test]
async fn the_sweep_at_start_unloads_what_a_crash_left_and_only_that() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    std::fs::write(d.path().join("short-modules.txt"), "3\tmodule-device-restore\t\n19\tmodule-echo-cancel\taec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink\n20\tmodule-echo-cancel\tsource_name=mine\n").unwrap();
    assert_eq!(super::super::aec::sweep(&d.path().join("pactl")).await, 1);
    assert_eq!(calls(d.path()), ["list short modules", "unload-module 19"]);
}

/// A `pactl unload-module` that hangs does not hold a worker and is killed after 2 s: the drop returns at once.
#[tokio::test]
async fn a_hanging_unload_on_drop_blocks_nothing_and_is_killed() {
    let d = tempfile::tempdir().unwrap();
    write_program(d.path().join("pactl"), "#!/bin/sh\nd=$(dirname \"$0\")\ncase \"$1\" in\n  load-module) echo 42 ;;\n  list) cat \"$d/$2-$3.txt\" 2>/dev/null ;;\n  unload-module) echo $$ > \"$d/hang.pid\"; exec sleep 60 ;;\nesac\n");
    with_nodes(d.path());
    let (aec, _) = super::super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    let t = std::time::Instant::now();
    drop(aec);
    assert!(t.elapsed() < Duration::from_millis(500), "the drop did not wait for pactl: {:?}", t.elapsed());
    for _ in 0..100 {
        if d.path().join("hang.pid").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid: u32 = read(d.path().join("hang.pid")).trim().parse().unwrap();
    assert!(Path::new(&format!("/proc/{pid}")).exists());
    tokio::time::sleep(Duration::from_millis(2300)).await;
    assert!(gone(pid), "killed after its 2 seconds");
}
