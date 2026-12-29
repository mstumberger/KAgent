//! The rule of ocr.md section 10.2 with small shell scripts for `lit` and `tesseract` that print the recorded fixtures.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde_json::json;

use super::locations::Locations;
use super::run::tests::script;
use super::*;

pub(super) const LIT_SL: &str = include_str!("fixtures/lit-parse-slovenian_01.json");
const LIT_MD: &str = include_str!("fixtures/lit-parse-table_01.md");
const TSV_SL: &str = include_str!("fixtures/tesseract-slovenian_01.tsv");

/// A folder with the stand-ins: `lit` printing `json` (and `md` for `--format markdown`), `tesseract` printing the TSV, and a
/// marker file `tesseract.ran` when it read an image.
pub(super) struct Env {
    pub(super) dir: tempfile::TempDir,
}

impl Env {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tesseract.tsv"), TSV_SL).unwrap();
        std::fs::write(dir.path().join("table.md"), LIT_MD).unwrap();
        Self { dir }
    }

    pub(super) fn p(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub(super) fn lit(self, json: &str) -> Self {
        std::fs::write(self.p("lit.json"), json).unwrap();
        let d = self.dir.path().display();
        script(self.dir.path(), "lit", &format!("case \"$*\" in *markdown*) cat {d}/table.md;; *) cat {d}/lit.json;; esac; echo \"$LITEPARSE_MODEL_DIR\" > {d}/lit.model-dir"));
        self
    }

    pub(super) fn tesseract(self, langs: &[&str]) -> Self {
        let d = self.dir.path().display();
        let list = langs.iter().map(|l| format!("echo {l};")).collect::<String>();
        script(self.dir.path(), "tesseract", &format!("if [ \"$1\" = --list-langs ]; then echo 'List of available languages (2):'; {list} exit 0; fi; echo \"$*\" > {d}/tesseract.ran; /usr/bin/env > {d}/tesseract.env; cat {d}/tesseract.tsv"));
        self
    }

    pub(super) fn slv_data(self) -> Self {
        std::fs::create_dir_all(self.p("tessdata")).unwrap();
        std::fs::write(self.p("tessdata/slv.traineddata"), b"x").unwrap();
        self
    }

    pub(super) fn ocr(&self, engine: &str) -> Arc<Ocr> {
        let mut s = Settings::defaults();
        s.patch(json!({"ocr": {"engine": engine}})).unwrap();
        Ocr::with_locations(Locations::fake(self.dir.path()), Arc::new(RwLock::new(s)))
    }

    pub(super) fn tesseract_ran(&self) -> bool {
        self.p("tesseract.ran").exists()
    }
}

pub(super) fn english(confidence: f64) -> String {
    json!({"total_pages": 1, "pages": [{"page": 1, "width": 100.0, "height": 20.0, "text": "cargo build finished in two seconds", "text_items": [
        {"text": "cargo build finished in two seconds", "x": 1.0, "y": 2.0, "width": 90.0, "height": 10.0, "font_name": "OCR", "font_size": 10.0, "confidence": confidence}]}]}).to_string()
}

pub(super) fn image(env: &Env) -> PathBuf {
    let p = env.p("in.png");
    std::fs::write(&p, b"png").unwrap();
    p
}

pub(super) async fn read(ocr: &Ocr, image: &Path) -> Result<Page, OcrError> {
    ocr.read(image, &ReadOptions::default()).await
}

#[tokio::test]
async fn with_only_ocria_installed_ocria_reads_even_slovenian() {
    let env = Env::new().lit(LIT_SL);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "ocria");
    assert!(page.text.contains("včeraj") && page.note.is_none());
    assert!(env.p("lit.model-dir").exists(), "lit got its model folder through the environment");
}

#[tokio::test]
async fn slovenian_text_is_read_again_by_tesseract_when_it_has_slv() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "tesseract");
    assert_eq!(page.note.as_deref(), Some("read again with Tesseract because the text looks Slovenian"));
    let args = std::fs::read_to_string(env.p("tesseract.ran")).unwrap();
    assert!(args.contains("-l slv+eng") && args.contains("--psm 6") && args.contains("tessedit_create_tsv=1"), "{args}");
    assert!(page.lines.len() == 2 && page.ms < 5_000);
}

#[tokio::test]
async fn own_language_data_is_given_by_argument_and_nothing_in_the_environment() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng"]).slv_data();
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "tesseract");
    let args = std::fs::read_to_string(env.p("tesseract.ran")).unwrap();
    let want = format!("stdout --tessdata-dir {}/tessdata -l slv+eng --psm 6", env.dir.path().display());
    assert!(args.contains(&want), "{args}");
    let child_env = std::fs::read_to_string(env.p("tesseract.env")).unwrap();
    assert!(!child_env.lines().any(|l| l.starts_with("TESSDATA_PREFIX=")), "{child_env}");
}

#[tokio::test]
async fn the_systems_language_data_gets_no_folder_argument() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    assert_eq!(read(&env.ocr("auto"), &image(&env)).await.unwrap().engine, "tesseract");
    let args = std::fs::read_to_string(env.p("tesseract.ran")).unwrap();
    assert!(!args.contains("--tessdata-dir") && args.contains("-l slv+eng"), "{args}");
    let child_env = std::fs::read_to_string(env.p("tesseract.env")).unwrap();
    assert!(!child_env.contains("TESSDATA_PREFIX"), "{child_env}");
}

#[tokio::test]
async fn english_text_stays_with_ocria_and_tesseract_is_not_even_run() {
    let env = Env::new().lit(&english(0.99)).tesseract(&["eng", "slv"]);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "ocria");
    assert!(!env.tesseract_ran());
}

#[tokio::test]
async fn slovenian_text_stays_with_ocria_when_tesseract_has_no_slovenian() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "osd"]);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "ocria");
    assert!(!env.tesseract_ran());
    // KAgent's own slv data makes it available.
    let env = Env::new().lit(LIT_SL).tesseract(&["eng"]).slv_data();
    assert_eq!(read(&env.ocr("auto"), &image(&env)).await.unwrap().engine, "tesseract");
}

#[tokio::test]
async fn with_only_tesseract_installed_it_reads() {
    let env = Env::new().tesseract(&["eng"]);
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "tesseract");
    assert!(std::fs::read_to_string(env.p("tesseract.ran")).unwrap().contains("-l eng "), "no slv, so eng only");
}

#[tokio::test]
async fn with_nothing_installed_the_error_says_where_to_get_it() {
    let env = Env::new();
    let e = read(&env.ocr("auto"), &image(&env)).await.unwrap_err();
    assert!(matches!(&e, OcrError::NotInstalled(m) if m.contains("Settings -> Models -> Text from images") && m.contains("OCR")), "{e}");
    assert!(!env.ocr("auto").any_installed());
}

#[tokio::test]
async fn a_forced_engine_is_the_only_one_asked() {
    let env = Env::new().lit(LIT_SL).tesseract(&["eng", "slv"]);
    assert_eq!(read(&env.ocr("ocria"), &image(&env)).await.unwrap().engine, "ocria", "forced OCRia never re-reads");
    assert!(!env.tesseract_ran());
    assert_eq!(read(&env.ocr("tesseract"), &image(&env)).await.unwrap().engine, "tesseract");
    let only_lit = Env::new().lit(LIT_SL);
    assert!(matches!(read(&only_lit.ocr("tesseract"), &image(&only_lit)).await, Err(OcrError::NotInstalled(_))));
    let only_tess = Env::new().tesseract(&["eng"]);
    assert!(matches!(read(&only_tess.ocr("ocria"), &image(&only_tess)).await, Err(OcrError::NotInstalled(_))));
}

#[tokio::test]
async fn a_failing_ocria_falls_back_to_tesseract_with_a_note() {
    let env = Env::new().tesseract(&["eng"]);
    script(env.dir.path(), "lit", "echo 'Error: Io(NotFound)' >&2; exit 1");
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert_eq!(page.engine, "tesseract");
    assert!(page.note.unwrap().contains("Error: Io(NotFound)"));
}

#[tokio::test]
async fn low_confidence_is_a_mean_under_0_6_on_each_engines_scale() {
    let env = Env::new().lit(&english(0.4));
    let page = read(&env.ocr("auto"), &image(&env)).await.unwrap();
    assert!(page.low_confidence, "lit reports 0..1");
    assert!(plain(&page).ends_with(&format!("({HARD_TO_READ})")));
    let ok = Env::new().lit(&english(0.61));
    let page = read(&ok.ocr("auto"), &image(&ok)).await.unwrap();
    assert!(!page.low_confidence && !plain(&page).contains(HARD_TO_READ));
    // Tesseract's 0..100: the same words at 40 are low, at 97 not.
    let tsv = |c: &str| format!("level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t0\t0\t10\t10\t{c}\tword\n");
    assert!(tesseract::parse_tsv(&tsv("40")).unwrap().low_confidence);
    assert!(!tesseract::parse_tsv(&tsv("97")).unwrap().low_confidence);
    assert!(!finish("ocria", String::new(), vec![], 0.0, 0.0).low_confidence, "no lines is not low confidence");
}

#[tokio::test]
async fn markdown_is_a_second_call_of_lit_and_bytes_are_read_through_a_temporary_file() {
    let env = Env::new().lit(LIT_SL);
    let ocr = env.ocr("ocria");
    let page = ocr.read(&image(&env), &ReadOptions { markdown: true }).await.unwrap();
    assert!(page.markdown.unwrap().starts_with("| Item | Qty |"));
    let page = ocr.read_bytes(b"png", "image/png", &ReadOptions::default()).await.unwrap();
    assert_eq!(page.engine, "ocria");
    let left: Vec<_> = std::fs::read_dir(env.p("tmp")).unwrap().collect();
    assert!(left.is_empty(), "the temporary file is removed: {left:?}");
}
