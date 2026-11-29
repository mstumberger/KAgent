//! `settings.ocr` (ocr.md section 10.2): which engine reads. Free for the `settings` tool: it only picks between two local programs.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    /// OCRia when it is installed, and Tesseract again when the text looks Slovenian.
    #[default]
    Auto,
    Ocria,
    Tesseract,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct OcrSection {
    pub engine: Engine,
}

impl OcrSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        Ok(())
    }
}

impl Settings {
    pub fn ocr_config(&self) -> OcrSection {
        self.section::<OcrSection>("ocr").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_default_is_auto_and_a_typo_or_an_unknown_engine_fails() {
        let mut s = Settings::defaults();
        assert_eq!(s.ocr_config().engine, Engine::Auto);
        s.patch(json!({"ocr": {"engine": "tesseract"}})).unwrap();
        assert_eq!(s.ocr_config().engine, Engine::Tesseract);
        for bad in [json!({"ocr": {"engin": "auto"}}), json!({"ocr": {"engine": "paddle"}}), json!({"ocr": 3})] {
            assert!(Settings::defaults().patch(bad.clone()).is_err(), "{bad}");
        }
    }
}
