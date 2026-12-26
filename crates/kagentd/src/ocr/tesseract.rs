//! Tesseract through its command line (ocr.md section 10): `tesseract <image> stdout [--tessdata-dir <folder>] -l <langs> --psm 6` with the TSV output.

use std::path::Path;

use async_trait::async_trait;

use super::locations::Locations;
use super::run::{Program, RunError};
use super::{finish, Line, OcrEngine, OcrError, Page, ReadOptions};

pub struct Tesseract {
    pub loc: Locations,
    /// `slv+eng` when the Slovenian data is there, else `eng`.
    pub langs: String,
    /// Whether the data is KAgent's own (given by `--tessdata-dir`, never by the environment) or the system's.
    pub own_data: bool,
}

/// The lines of Tesseract's TSV (`tessedit_create_tsv`): words (level 5) grouped by block, paragraph and line.
/// The confidence of a word is 0 to 100, a line's is their mean divided by 100.
pub fn parse_tsv(raw: &str) -> Result<Page, OcrError> {
    let mut rows = raw.lines();
    if !rows.next().is_some_and(|h| h.starts_with("level\tpage_num")) {
        return Err(OcrError::Failed("Tesseract's answer is not a TSV table".into()));
    }
    let (mut width, mut height) = (0.0, 0.0);
    // (key, words, left, top, right, bottom, confidences)
    let mut lines: Vec<LineRow> = Vec::new();
    for row in rows {
        let f: Vec<&str> = row.split('\t').collect();
        if f.len() < 12 {
            continue;
        }
        let n = |i: usize| f[i].trim().parse::<f64>().unwrap_or(0.0);
        match f[0] {
            "1" => (width, height) = (n(8), n(9)),
            "5" if n(10) >= 0.0 && !f[11].trim().is_empty() => {
                let key = (n(2) as u32, n(3) as u32, n(4) as u32);
                let (l, t, r, b) = (n(6), n(7), n(6) + n(8), n(7) + n(9));
                match lines.last_mut().filter(|x| x.0 == key) {
                    Some(x) => {
                        x.1.push(f[11].trim().to_string());
                        (x.2, x.3, x.4, x.5) = (x.2.min(l), x.3.min(t), x.4.max(r), x.5.max(b));
                        x.6.push(n(10));
                    }
                    None => lines.push((key, vec![f[11].trim().to_string()], l, t, r, b, vec![n(10)])),
                }
            }
            _ => {}
        }
    }
    let lines: Vec<Line> = lines.into_iter().map(|(_, words, l, t, r, b, conf)| Line { text: words.join(" "), bbox: [l, t, r - l, b - t], confidence: conf.iter().sum::<f64>() / conf.len() as f64 / 100.0 }).collect();
    let text = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    Ok(finish("tesseract", text, lines, width, height))
}

impl Tesseract {
    /// The call of `tesseract`; KAgent's own language data is asked of the models folder's guard (an error when it is not ready).
    fn program(&self, image: &Path) -> Result<Program, OcrError> {
        let Some(tesseract) = self.loc.tesseract.as_ref() else { return Err(OcrError::NotInstalled("Tesseract is not installed on this system".into())) };
        let mut p = Program::new(tesseract).arg(image).arg("stdout");
        if self.own_data {
            let data = self.loc.models_root(super::locations::Dir::Tessdata).map_err(|why| OcrError::Failed(format!("Tesseract: {why}")))?;
            p = p.arg("--tessdata-dir").arg(data);
        }
        Ok(p.args(["-l", &self.langs, "--psm", "6", "-c", "tessedit_create_tsv=1"]))
    }
}

#[async_trait]
impl OcrEngine for Tesseract {
    async fn read(&self, image: &Path, _opts: &ReadOptions) -> Result<Page, OcrError> {
        let program = self.program(image)?;
        let raw = program.run().await.map_err(|e: RunError| OcrError::Failed(format!("Tesseract: {e}")))?;
        parse_tsv(&String::from_utf8_lossy(&raw))
    }
}

type LineRow = ((u32, u32, u32), Vec<String>, f64, f64, f64, f64, Vec<f64>);

#[cfg(test)]
mod tests {
    use super::*;

    const SLOVENIAN: &str = include_str!("fixtures/tesseract-slovenian_01.tsv");

    #[test]
    fn the_recorded_tsv_is_two_lines_with_their_boxes_and_a_0_to_1_confidence() {
        let page = parse_tsv(SLOVENIAN).unwrap();
        assert_eq!(page.lines.len(), 2);
        assert!(page.lines[0].text.starts_with("Kdo je včeraj kuhal čaj iz šipka in žajblja za vso družino? Čez noč je zapadlo petnajst"), "{}", page.lines[0].text);
        assert!(page.lines[1].text.starts_with("centimetrov novega snega. Škof je v četrtek"));
        assert_eq!((page.width, page.height, page.engine.as_str()), (700.0, 88.0, "tesseract"));
        // left 31, right 557 + 55: the box is the union of the words.
        assert_eq!(page.lines[0].bbox[0], 31.0);
        assert_eq!(page.lines[0].bbox[0] + page.lines[0].bbox[2], 612.0);
        let c = page.lines[0].confidence;
        assert!(c > 0.9 && c <= 1.0, "a mean of 0..100 scaled to 0..1, not {c}");
        assert!(!page.low_confidence);
    }

    #[test]
    fn a_word_with_confidence_minus_one_is_a_layout_row_not_a_word() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t0\t0\t10\t10\t-1\tghost\n5\t1\t1\t1\t1\t2\t12\t0\t10\t10\t90\treal\n";
        let page = parse_tsv(tsv).unwrap();
        assert_eq!(page.text, "real");
    }

    #[test]
    fn something_that_is_not_a_tsv_is_an_error() {
        assert!(parse_tsv("Kdo je včeraj").is_err());
        assert!(parse_tsv("").is_err());
    }
}
