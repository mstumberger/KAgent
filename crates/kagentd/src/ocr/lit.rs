//! OCRia-nano-1 through the vendor's `lit` helper program (ocr.md section 10): `lit parse <image> --format json`.

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;

use super::locations::Locations;
use super::run::{Program, RunError};
use super::{finish, Line, OcrEngine, OcrError, Page, ReadOptions};

pub struct Lit {
    pub loc: Locations,
}

#[derive(Deserialize)]
pub(super) struct Doc {
    /// The pages of the document, not of the answer (a PDF read with `--target-pages` still says how long it is).
    #[serde(default)]
    pub total_pages: u32,
    #[serde(default)]
    pub pages: Vec<DocPage>,
}

#[derive(Deserialize)]
pub(super) struct DocPage {
    /// 1-based number in the document.
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    height: f64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    text_items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    text: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    /// 0 to 1.
    #[serde(default)]
    confidence: f64,
    /// `lit` 2.21.4 writes "OCR" on every item it read with OCR and the font of the PDF on the others (recorded, not documented).
    #[serde(default)]
    font_name: Option<String>,
}

/// Whether the page was read by OCR: any item has the font name "OCR", or no item has a font name at all (the conservative answer).
pub(super) fn ocr_page(page: &DocPage) -> bool {
    page.text_items.iter().any(|i| i.font_name.as_deref() == Some("OCR")) || page.text_items.iter().all(|i| i.font_name.is_none())
}

/// The document of `lit parse --format json`.
pub(super) fn parse_doc(raw: &[u8]) -> Result<Doc, OcrError> {
    serde_json::from_slice(raw).map_err(|e| OcrError::Failed(format!("OCRia's answer could not be read ({e})")))
}

/// The page of the first page of `lit parse --format json`.
pub fn parse_json(raw: &[u8]) -> Result<Page, OcrError> {
    let page = parse_doc(raw)?.pages.into_iter().next().ok_or_else(|| OcrError::Failed("OCRia's answer has no page".into()))?;
    Ok(page_of(page))
}

/// A page the way the rest of the module has it: the lines, the text and the mean confidence.
pub(super) fn page_of(page: DocPage) -> Page {
    let lines: Vec<Line> = page.text_items.into_iter().filter(|i| !i.text.trim().is_empty()).map(|i| Line { text: i.text, bbox: [i.x, i.y, i.width, i.height], confidence: i.confidence }).collect();
    let text = if page.text.trim().is_empty() { lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n") } else { page.text };
    finish("ocria", text.trim().to_string(), lines, page.width, page.height)
}

impl Lit {
    /// The call of `lit`; its model folder is the models folder's, asked of the guard (an error when that folder is not ready).
    fn program(&self, image: &Path, format: &str) -> Result<Program, OcrError> {
        let models = self.loc.models_root(super::locations::Dir::Models).map_err(|why| OcrError::Failed(format!("OCRia: {why}")))?;
        Ok(Program::new(&self.loc.lit)
            .arg("parse")
            .arg(image)
            .args(["--format", format, "-q", "--num-workers", "1", "--ocr-backend", "ocria-nano"])
            .env("LITEPARSE_MODEL_DIR", models))
    }
}

fn failed(e: RunError) -> OcrError {
    OcrError::Failed(format!("OCRia: {e}"))
}

#[async_trait]
impl OcrEngine for Lit {
    async fn read(&self, image: &Path, opts: &ReadOptions) -> Result<Page, OcrError> {
        let raw = self.program(image, "json")?.run().await.map_err(failed)?;
        let mut page = parse_json(&raw)?;
        if opts.markdown {
            let md = self.program(image, "markdown")?.run().await.map_err(failed)?;
            let md = String::from_utf8_lossy(&md).trim().to_string();
            page.markdown = Some(md).filter(|m| !m.is_empty());
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOVENIAN: &str = include_str!("fixtures/lit-parse-slovenian_01.json");

    #[test]
    fn the_recorded_json_of_a_slovenian_image_is_two_lines_with_confidence() {
        let page = parse_json(SLOVENIAN.as_bytes()).unwrap();
        assert_eq!(page.lines.len(), 2);
        assert_eq!(page.lines[0].text, "Kdo je včeraj kuhal čaj iz šipka in žajblja za vso družino? Čez noč je zapadlo petnajst");
        assert_eq!(page.lines[0].bbox, [12.253499, 10.054799, 283.581, 10.584]);
        assert!((page.lines[0].confidence - 0.974).abs() < 1e-9, "the scale is 0 to 1");
        assert!(page.text.contains("Škof je v četrtek") && page.text.contains('\n'));
        assert_eq!((page.width, page.height, page.engine.as_str(), page.low_confidence), (336.0, 42.24, "ocria", false));
    }

    #[test]
    fn a_page_is_ocr_when_an_item_says_ocr_or_no_item_has_a_font() {
        let doc = parse_doc(include_bytes!("fixtures/lit-parse-twopage.json")).unwrap();
        assert_eq!(doc.pages.iter().map(ocr_page).collect::<Vec<_>>(), [false, true], "recorded: page 1 is the text layer, page 2 the OCR");
        let item = |font: Option<&str>| Item { text: "x".into(), x: 0.0, y: 0.0, width: 1.0, height: 1.0, confidence: 1.0, font_name: font.map(str::to_string) };
        let page = |items: Vec<Item>| DocPage { page: 1, width: 1.0, height: 1.0, text: "x".into(), text_items: items };
        assert!(ocr_page(&page(vec![item(None), item(None)])), "no font name anywhere counts as OCR");
        assert!(ocr_page(&page(vec![item(Some("Helvetica")), item(Some("OCR"))])));
        assert!(!ocr_page(&page(vec![item(Some("Helvetica"))])));
    }

    #[test]
    fn an_answer_that_is_not_the_json_of_lit_is_an_error() {
        assert!(parse_json(b"not json").is_err());
        assert!(parse_json(br#"{"total_pages": 0, "pages": []}"#).is_err());
        assert!(parse_json(b"").is_err());
    }
}
