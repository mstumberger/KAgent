//! The OCR engines as the agent loop sees them (`LocalReader`, ocr.md section 10.6): `vision.images` says how the images of a turn go,
//! the engines say what the text of an image is.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::agent::vision::{ImageMode, LocalReader, LocalText};

use super::settings::Images;
use super::{engine_label, plain, Ocr, ReadOptions};

pub struct Reader {
    ocr: Arc<Ocr>,
}

impl Reader {
    pub fn new(ocr: Arc<Ocr>) -> Arc<Self> {
        Arc::new(Self { ocr })
    }
}

#[async_trait]
impl LocalReader for Reader {
    fn mode(&self) -> ImageMode {
        let images = self.ocr.settings.read().unwrap().vision_config().images;
        match images {
            Images::Picture => ImageMode::Picture,
            // Text only is a promise about pixels: it holds even when the engine is gone (the images then say nothing could be read).
            Images::TextOnly => ImageMode::TextOnly,
            Images::TextFirst if self.ocr.any_installed() => ImageMode::TextFirst,
            Images::TextFirst => ImageMode::Picture,
        }
    }

    async fn read(&self, bytes: Vec<u8>, mime: &str) -> Option<LocalText> {
        if !self.ocr.any_installed() {
            return None;
        }
        match self.ocr.read_bytes(&bytes, mime, &ReadOptions::default()).await {
            Ok(page) => Some(LocalText { lines: page.text.lines().filter(|l| !l.trim().is_empty()).count(), text: plain(&page), engine: engine_label(&page.engine).to_string() }),
            Err(e) => {
                tracing::warn!("an image could not be read locally: {e}");
                None
            }
        }
    }
}
