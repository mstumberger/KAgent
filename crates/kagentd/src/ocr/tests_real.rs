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
