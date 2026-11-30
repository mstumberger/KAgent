//! The real engines on two images of the measurement (`KAGENT_IT_OCR=1`, read-only): the `lit` and the Tesseract data of
//! `~/.cache/kagent-ocr-bench` on `scripts/ocr-bench/images`, compared with `scripts/ocr-bench/expected`. Skipped without the variable.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use super::locations::Locations;
use super::*;

fn normalised(s: &str) -> Vec<char> {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect()
}

/// Character error rate: edit distance over the length of the reference.
fn cer(reference: &str, got: &str) -> f64 {
    let (a, b) = (normalised(reference), normalised(got));
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()] as f64 / a.len().max(1) as f64
}

#[tokio::test]
async fn real_engines() {
    if std::env::var("KAGENT_IT_OCR").as_deref() != Ok("1") {
        eprintln!("skipped: set KAGENT_IT_OCR=1 to run the real lit and Tesseract on the images of scripts/ocr-bench");
        return;
    }
    let cache = PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/kagent-ocr-bench");
    let bench = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ocr-bench");
    let mut loc = Locations::under(&cache.join("unused"));
    loc.lit = cache.join("lit/lit-linux-x64/lit");
    loc.models = cache.join("liteparse-models");
    loc.tessdata = cache.join("tessdata");
    // Not the fake seam: the real size check of the pins is only for the daemon's own folder, the bench folder is the owner's download.
    loc.fake = true;
    assert!(loc.lit.is_file() && loc.tesseract.is_some(), "the bench folder and the system Tesseract must be there");
    let ocr = Ocr::with_locations(loc, Arc::new(RwLock::new(crate::settings::Settings::defaults())));
    assert!(ocr.slv_available().await, "the bench folder has slv data");
    // (image, engine the rule should end with, the largest error rate accepted: the measurement had 0.14 % and 2.55 %)
    for (name, engine, limit) in [("slovenian_01", "tesseract", 0.03), ("terminal_01", "ocria", 0.08)] {
        let expected = std::fs::read_to_string(bench.join(format!("expected/{name}.txt"))).unwrap();
        let page = ocr.read(&bench.join(format!("images/{name}.png")), &ReadOptions::default()).await.unwrap();
        let rate = cer(&expected, &page.text);
        eprintln!("{name}: engine {} in {} ms, error rate {:.2} %, low confidence {}, note {:?}", page.engine, page.ms, rate * 100.0, page.low_confidence, page.note);
        assert_eq!(page.engine, engine, "{name}: the rule picked the other engine");
        assert!(rate <= limit, "{name}: error rate {rate} over {limit}: {}", page.text);
        assert!(page.ms < 5_000);
    }
}

/// One look of a text-goal screen watch on a bench image through the fake screenshot seam (O3): the real engines read the frame, the
/// plain match decides, and no vision model exists. A goal that is not on the screen is not a hit.
#[tokio::test]
async fn a_text_goal_look_of_a_screen_watch_on_a_bench_image() {
    use crate::screen_watch::tests::{args, rig, settle};
    use crate::screen_watch::{Kind, State, StartArgs};
    use std::sync::atomic::Ordering;
    if std::env::var("KAGENT_IT_OCR").as_deref() != Ok("1") {
        eprintln!("skipped: set KAGENT_IT_OCR=1 to read a bench image with the real engines as a screen watch");
        return;
    }
    let _seams = crate::seams::test_guard();
    let cache = PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/kagent-ocr-bench");
    let bench = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ocr-bench");
    let mut loc = Locations::under(&cache.join("unused"));
    loc.lit = cache.join("lit/lit-linux-x64/lit");
    loc.models = cache.join("liteparse-models");
    loc.tessdata = cache.join("tessdata");
    loc.fake = true;
    // The frame the daemon's own capture finds: the bench image, as a fake screenshot.
    std::env::set_var("KAGENT_FAKE_SCREENSHOT", bench.join("images/terminal_01.png"));
    let engine_root = tempfile::tempdir().unwrap();
    loc.root = engine_root.path().to_path_buf();
    let ocr = Ocr::with_locations(loc, Arc::new(RwLock::new(crate::settings::Settings::defaults())));
    let r = rig();
    r.fake.no_model.store(true, Ordering::SeqCst);
    r.fake.ocr.store(true, Ordering::SeqCst);
    r.fake.real_grab.store(true, Ordering::SeqCst);
    *r.fake.engine.lock().unwrap() = Some(ocr);
    let started = std::time::Instant::now();
    let w = r.sw.start(args("tell me when it says 'Compiling demo'")).await.unwrap();
    assert_eq!(w.kind, Kind::Text);
    let done = settle(&r.sw).await;
    eprintln!("text goal 'Compiling demo' on terminal_01: {:?} after {} looks in {} ms, note {:?}", done.state, done.looks, started.elapsed().as_millis(), done.last_note);
    assert_eq!(done.state, State::Met);
    assert!(done.last_note.to_lowercase().contains("compiling demo"), "{}", done.last_note);
    assert_eq!(r.fake.local_calls.load(Ordering::SeqCst), 0, "no model was asked");
    assert!(std::fs::read_dir(engine_root.path().join("tmp")).map(|mut d| d.next().is_none()).unwrap_or(true), "no frame is left");
    // Words that are not on that screen: not a hit (one minute of looks, paused clock not available here: a short watch).
    let r2 = rig();
    r2.fake.no_model.store(true, Ordering::SeqCst);
    r2.fake.ocr.store(true, Ordering::SeqCst);
    r2.fake.real_grab.store(true, Ordering::SeqCst);
    let ocr2 = r.fake.engine.lock().unwrap().clone();
    *r2.fake.engine.lock().unwrap() = ocr2;
    let w = r2.sw.start(StartArgs { minutes: Some(1), every_sec: Some(60), ..args("when it says 'Deployment succeeded'") }).await.unwrap();
    assert_eq!(w.kind, Kind::Text);
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    let now = r2.sw.current().expect("still watching: the words are not on the screen");
    eprintln!("text goal 'Deployment succeeded': {} looks, note {:?}", now.looks, now.last_note);
    assert_eq!(now.last_note, "not seen yet");
    r2.sw.stop();
    std::env::remove_var("KAGENT_FAKE_SCREENSHOT");
}

/// A two-page PDF made inside the test (page 1 a text layer, page 2 a picture of a terminal with no text layer) read by the real `lit`
/// (ocr.md section 12.7). `KAGENT_IT_OCR_KEEP=<folder>` also leaves the PDF there, to record the fixtures with the real program.
#[tokio::test]
async fn a_two_page_pdf_is_read_by_the_real_lit_text_layer_and_ocr() {
    if std::env::var("KAGENT_IT_OCR").as_deref() != Ok("1") {
        eprintln!("skipped: set KAGENT_IT_OCR=1 to read a made PDF with the real lit");
        return;
    }
    let cache = PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/kagent-ocr-bench");
    let bench = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ocr-bench");
    let mut loc = Locations::under(&cache.join("unused"));
    loc.lit = cache.join("lit/lit-linux-x64/lit");
    loc.models = cache.join("liteparse-models");
    loc.fake = true;
    let ocr = Ocr::with_locations(loc, Arc::new(RwLock::new(crate::settings::Settings::defaults())));
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("two.pdf");
    std::fs::write(&pdf, super::pdf_fixture::two_page_pdf(&bench.join("images/terminal_01.png"))).unwrap();
    if let Ok(keep) = std::env::var("KAGENT_IT_OCR_KEEP") {
        std::fs::copy(&pdf, Path::new(&keep).join("two.pdf")).unwrap();
    }
    let read = ocr.read_pdf(&pdf, &[1, 2], true).await.unwrap();
    eprintln!("two-page PDF: {} pages of {} in {} ms, page 1 {:?}, page 2 starts {:?}", read.pages.len(), read.total_pages, read.ms, read.pages[0].page.text, read.pages[1].page.text.lines().next());
    assert_eq!((read.total_pages, read.pages.len(), read.missing.is_empty()), (2, 2, true));
    assert!(read.pages[0].page.text.contains("Quarterly report") && read.pages[0].page.text.contains("1234 euro"), "the text layer: {}", read.pages[0].page.text);
    let two = &read.pages[1].page.text;
    assert!(two.contains("cargo test") && two.contains("Compiling demo") && two.contains("README.md"), "the OCR of the picture: {two}");
    assert!(read.pages[1].page.markdown.as_deref().is_some_and(|m| m.contains("Compiling demo") && !m.contains("img_p2")), "markdown, images off: {:?}", read.pages[1].page.markdown);
    // Nothing of the reader is left behind, and a page past the end is said, not a hang.
    let past = ocr.read_pdf(&pdf, &[7, 8], false).await.unwrap_err().to_string();
    assert!(past.contains("the document has 2 pages"), "{past}");
    let t = std::time::Instant::now();
    let damaged = dir.path().join("bad.pdf");
    std::fs::write(&damaged, b"%PDF-1.4\ngarbage").unwrap();
    let e = ocr.read_pdf(&damaged, &[1], false).await.unwrap_err().to_string();
    assert!(e.contains("damaged or is not a PDF") && t.elapsed().as_secs() < 10, "{e}");
}
