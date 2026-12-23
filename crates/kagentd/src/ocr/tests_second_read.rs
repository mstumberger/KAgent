//! The Slovenian second read of ocr.md section 10.2 with stand-in programs: when Tesseract's page is not used, and when no second read happens.

use super::tests::{image, read, Env, LIT_SL};

const TSV_HEADER: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";

#[tokio::test]
async fn an_empty_tsv_keeps_the_ocria_text_with_the_note() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    std::fs::write(env.p("tesseract.tsv"), TSV_HEADER).unwrap();
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert!(env.tesseract_ran(), "Tesseract was asked");
    assert_eq!(page.engine, "ocria");
    assert!(page.text.contains("v\u{10d}eraj"), "OCRia's text is returned: {}", page.text);
    let note = page.note.unwrap();
    assert!(note.contains("Tesseract read it again") && note.contains("Tesseract read no text") && note.contains("OCRia's is kept"), "{note}");
}

#[tokio::test]
async fn forced_ocria_never_runs_tesseract_even_for_slovenian() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    let page = read(&env.ocr("ocria"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "ocria");
    assert!(page.note.is_none());
    assert!(!env.tesseract_ran());
}

#[tokio::test]
async fn forced_tesseract_never_runs_lit() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    let page = read(&env.ocr("tesseract"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "tesseract");
    assert!(env.tesseract_ran());
    assert!(!env.p("lit.model-dir").exists(), "the lit stand-in writes this file when it runs");
}

#[tokio::test]
async fn without_tesseract_on_the_path_only_ocria_reads() {
    let env = Env::new().lit(LIT_SL);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "ocria");
    assert!(page.note.is_none(), "no second engine is invented: {:?}", page.note);
    assert!(!env.tesseract_ran());
}
