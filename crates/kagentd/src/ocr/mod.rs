//! Local OCR (ocr.md section 10): the text of an image, read on this machine by a helper program. Two engines behind one
//! trait, OCRia-nano-1 through `lit` and Tesseract, and the rule that picks one. The files, the install and the routes
//! are in the other modules of this folder.

pub mod attach;
pub mod lang;
pub mod http;
pub mod install;
pub mod lit;
pub mod office;
pub mod office_xml;
pub mod office_grid;
pub mod office_lines;
pub mod office_odp;
pub mod office_odp_page;
pub mod office_pptx;
pub mod office_pptx_text;
pub mod office_ods;
pub mod office_ods_cell;
pub mod office_pkg;
pub mod office_xlsx;
pub mod office_xlsx_fmt;
pub mod office_xlsx_parts;
pub mod office_zip;
pub mod xml_scan;
pub mod password;
pub mod unlock;
pub mod unlocking;
pub mod locations;
pub mod pdf;
pub mod pdf_render;
pub mod pins;
pub mod reader;
pub mod run;
pub mod screen;
pub mod second_read;
pub mod settings;
pub mod tesseract;
pub mod tool;
pub mod unpack;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_office;
#[cfg(test)]
mod tests_second_read;
#[cfg(test)]
mod tests_office_limits;
#[cfg(test)]
mod tests_office_fuzz;
#[cfg(test)]
mod tests_ods;
#[cfg(test)]
mod tests_xlsx;
#[cfg(test)]
mod tests_pptx;
#[cfg(test)]
mod tests_odp;
#[cfg(test)]
mod tests_office_bounds;
#[cfg(test)]
mod tests_office_fence;
#[cfg(test)]
mod tests_office_hidden;
#[cfg(test)]
mod tests_office_scan;
#[cfg(test)]
mod tests_office_tool;
#[cfg(test)]
mod tests_office_real;
#[cfg(test)]
pub(crate) mod testzip;
#[cfg(test)]
mod tests_tool;
#[cfg(test)]
mod tests_turn;
#[cfg(test)]
pub(crate) mod pdf_fixture;
#[cfg(test)]
mod tests_pdf;
#[cfg(test)]
mod tests_attach;
#[cfg(test)]
mod tests_password;
#[cfg(test)]
mod tests_real;
#[cfg(test)]
pub(crate) mod tests_screen;

use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::Serialize;

use self::locations::Locations;
use self::run::Program;
use self::settings::Engine;
use crate::settings::Settings;

/// What a result ends with when the mean confidence is low.
pub const HARD_TO_READ: &str = "parts of this were hard to read";
/// Said when no engine is installed.
pub const NONE_INSTALLED: &str = "No OCR engine is installed: install one in Settings -> Local models -> Text from images (OCR).";
/// The mean line confidence (0 to 1) under which a page is `low_confidence`.
pub const LOW_CONFIDENCE: f64 = 0.6;
const LANGS_FOR: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    /// The engine asked for is not installed: where to get it.
    NotInstalled(String),
    Failed(String),
}

impl std::fmt::Display for OcrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled(s) | Self::Failed(s) => f.write_str(s),
        }
    }
}

/// One line (or table cell) of text with its box `[x, y, width, height]` and its confidence, 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub text: String,
    pub bbox: [f64; 4],
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    pub lines: Vec<Line>,
    pub width: f64,
    pub height: f64,
    /// `ocria` or `tesseract`.
    pub engine: String,
    pub ms: u64,
    pub low_confidence: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The name of an engine as the owner reads it.
pub fn engine_label(id: &str) -> &'static str {
    if id == "tesseract" { "Tesseract" } else { "OCRia-nano-1" }
}

/// A page from what an engine read: `low_confidence` is the mean confidence of the lines under 0.6.
pub fn finish(engine: &str, text: String, lines: Vec<Line>, width: f64, height: f64) -> Page {
    let low = !lines.is_empty() && lines.iter().map(|l| l.confidence).sum::<f64>() / (lines.len() as f64) < LOW_CONFIDENCE;
    Page { text, markdown: None, lines, width, height, engine: engine.into(), ms: 0, low_confidence: low, note: None }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReadOptions {
    /// Ask for the Markdown form too (OCRia only).
    pub markdown: bool,
}

#[async_trait]
pub trait OcrEngine: Send + Sync {
    async fn read(&self, image: &Path, opts: &ReadOptions) -> Result<Page, OcrError>;
}

pub struct Ocr {
    pub(crate) loc: Locations,
    pub(crate) settings: Arc<RwLock<Settings>>,
    /// The languages `tesseract --list-langs` gave, and when.
    langs: Mutex<Option<(Instant, Vec<String>)>>,
    /// The version line of the system's Tesseract, asked once.
    version: Mutex<Option<Option<String>>>,
    /// The downloads and the events, once the daemon has made them (`connect`).
    pub(crate) link: std::sync::OnceLock<install::Link>,
    pub(crate) phase: Mutex<install::Phase>,
    /// The cards that wait for the password of a PDF (ocr.md section 12.10).
    pub passwords: password::Passwords,
}

impl Ocr {
    pub fn new(data: &Path, settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        let loc = Locations::resolve(data);
        // A call KAgent stopped in the middle of left its copies of a PDF with a password (ocr.md section 12.10).
        unlocking::clean_leftovers(&loc.root);
        Self::with_locations(loc, settings)
    }

    pub fn with_locations(loc: Locations, settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        Arc::new(Self { loc, settings, langs: Mutex::new(None), version: Mutex::new(None), link: Default::default(), phase: Mutex::new(install::Phase::Idle), passwords: Default::default() })
    }

    pub fn engine_setting(&self) -> Engine {
        self.settings.read().unwrap().ocr_config().engine
    }

    pub fn ocria_installed(&self) -> bool {
        self.loc.ocria_installed()
    }

    pub fn tesseract_present(&self) -> bool {
        self.loc.tesseract.is_some()
    }

    /// Whether any engine can read now, under the engine the owner chose.
    pub fn any_installed(&self) -> bool {
        match self.engine_setting() {
            Engine::Ocria => self.ocria_installed(),
            Engine::Tesseract => self.tesseract_present(),
            Engine::Auto => self.ocria_installed() || self.tesseract_present(),
        }
    }

    /// The languages of the system's Tesseract (`--list-langs`), kept for 30 seconds.
    pub async fn system_langs(&self) -> Vec<String> {
        if let Some((at, langs)) = self.langs.lock().unwrap().as_ref() {
            if at.elapsed() < LANGS_FOR {
                return langs.clone();
            }
        }
        let langs = match &self.loc.tesseract {
            Some(path) => match Program::new(path).arg("--list-langs").run_with(Duration::from_secs(5), 64 * 1024).await {
                Ok(out) => String::from_utf8_lossy(&out).lines().skip(1).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        *self.langs.lock().unwrap() = Some((Instant::now(), langs.clone()));
        langs
    }

    /// Whether Tesseract can read Slovenian: it is there, with KAgent's `slv` data or the system's.
    pub async fn slv_available(&self) -> bool {
        self.tesseract_present() && (self.loc.own_tessdata() || self.system_langs().await.iter().any(|l| l == "slv"))
    }

    async fn tesseract_engine(&self) -> tesseract::Tesseract {
        let own_data = self.loc.own_tessdata();
        let slv = self.slv_available().await;
        tesseract::Tesseract { loc: self.loc.clone(), langs: if slv { "slv+eng" } else { "eng" }.into(), own_data }
    }

    /// Read an image file under the rule of `ocr.engine` (ocr.md section 10.2).
    pub async fn read(&self, image: &Path, opts: &ReadOptions) -> Result<Page, OcrError> {
        let started = Instant::now();
        let mut page = self.pick_and_read(image, opts).await?;
        page.ms = started.elapsed().as_millis() as u64;
        Ok(page)
    }

    async fn pick_and_read(&self, image: &Path, opts: &ReadOptions) -> Result<Page, OcrError> {
        let (ocria, tess) = (self.ocria_installed(), self.tesseract_present());
        let lit = lit::Lit { loc: self.loc.clone() };
        match self.engine_setting() {
            Engine::Ocria if !ocria => Err(OcrError::NotInstalled("OCRia-nano-1 is not installed: install it in Settings -> Local models -> Text from images (OCR).".into())),
            Engine::Ocria => lit.read(image, opts).await,
            Engine::Tesseract if !tess => Err(OcrError::NotInstalled("Tesseract is not installed on this system: install it with your package manager, or pick another engine in Settings -> Local models -> Text from images (OCR).".into())),
            Engine::Tesseract => self.tesseract_engine().await.read(image, opts).await,
            Engine::Auto if !ocria && !tess => Err(OcrError::NotInstalled(NONE_INSTALLED.into())),
            Engine::Auto if !ocria => self.tesseract_engine().await.read(image, opts).await,
            Engine::Auto => {
                let page = match lit.read(image, opts).await {
                    Ok(p) => p,
                    // OCRia failed and Tesseract is there: it reads instead.
                    Err(e) if tess => {
                        let mut p = self.tesseract_engine().await.read(image, opts).await?;
                        p.note = Some(format!("{e}; read with Tesseract instead"));
                        return Ok(p);
                    }
                    Err(e) => return Err(e),
                };
                if lang::looks_slovenian(&page.text) && self.slv_available().await {
                    match self.tesseract_engine().await.read(image, opts).await {
                        Ok(again) => return Ok(second_read::choose(page, again)),
                        Err(e) => {
                            let mut page = page;
                            page.note = Some(format!("the text looks Slovenian but Tesseract could not read it again ({e})"));
                            return Ok(page);
                        }
                    }
                }
                Ok(page)
            }
        }
    }

    /// Read the bytes of an image: written to a file of `<ocr>/tmp` for the helper program, removed after.
    pub async fn read_bytes(&self, bytes: &[u8], mime: &str, opts: &ReadOptions) -> Result<Page, OcrError> {
        let ext = match mime {
            "image/jpeg" | "image/jpg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        let dir = self.loc.root.join("tmp");
        std::fs::create_dir_all(&dir).map_err(|e| OcrError::Failed(format!("the working folder {} could not be made ({e})", dir.display())))?;
        let file = dir.join(format!("read-{}.{ext}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&file, bytes).map_err(|e| OcrError::Failed(format!("the image could not be written for the reader ({e})")))?;
        let page = self.read(&file, opts).await;
        let _ = std::fs::remove_file(&file);
        page
    }
}

/// The text of a page for a model: the text, and the note about hard-to-read parts.
pub fn plain(page: &Page) -> String {
    let mut out = page.text.clone();
    if page.low_confidence {
        out.push_str(&format!("\n({HARD_TO_READ})"));
    }
    out
}

/// The type of an image by its first bytes: PNG, JPEG or WebP, else `None`.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl Ocr {
    /// The version of the system's Tesseract (`5.5.0`), asked once; `None` when it is not there or does not say.
    pub async fn tesseract_version(&self) -> Option<String> {
        if let Some(v) = self.version.lock().unwrap().clone() {
            return v;
        }
        let v = match &self.loc.tesseract {
            Some(path) => Program::new(path).arg("--version").run_with(Duration::from_secs(5), 64 * 1024).await.ok().and_then(|o| String::from_utf8_lossy(&o).lines().next().and_then(|l| l.strip_prefix("tesseract ")).map(|v| v.trim().to_string())),
            None => None,
        };
        *self.version.lock().unwrap() = Some(v.clone());
        v
    }
}
