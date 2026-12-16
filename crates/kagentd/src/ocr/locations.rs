//! Where the helper programs and their files are (ocr.md section 10.3), and the test seam `KAGENT_FAKE_OCR`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::pins;

/// The paths of the OCR files. `fake` marks the test seam: the model and the language data count as installed.
#[derive(Debug, Clone)]
pub struct Locations {
    /// `<data>/ocr`.
    pub root: PathBuf,
    pub lit: PathBuf,
    /// `LITEPARSE_MODEL_DIR`.
    pub models: PathBuf,
    /// KAgent's own language files; Tesseract's own data is used when the system has `slv`.
    pub tessdata: PathBuf,
    /// The `tesseract` program, found on the PATH.
    pub tesseract: Option<PathBuf>,
    /// The helper that opens a PDF with its password (`kagentd pdf-unlock`, ocr.md section 12.10): this program itself.
    pub unlocker: PathBuf,
    pub fake: bool,
    /// What is downloaded and how it is checked.
    pub pins: Arc<pins::Pins>,
}

impl Locations {
    pub fn under(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            lit: root.join("lit").join("lit"),
            models: root.join("models"),
            tessdata: root.join("tessdata"),
            tesseract: kagent_core::tools::xdg::which("tesseract"),
            unlocker: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kagentd")),
            fake: false,
            pins: Arc::new(pins::Pins::real()),
        }
    }

    /// The daemon's: `<data>/ocr`, or the folder of `KAGENT_FAKE_OCR` in a debug build (`seams.rs`).
    pub fn resolve(data: &Path) -> Self {
        match crate::seams::seam("KAGENT_FAKE_OCR") {
            Some(dir) => Self::fake(Path::new(&dir)),
            None => Self::under(&data.join("ocr")),
        }
    }

    /// `lit` and `tesseract` are the programs in `dir`; nothing is looked up on the machine.
    pub fn fake(dir: &Path) -> Self {
        Self { root: dir.to_path_buf(), lit: dir.join("lit"), models: dir.join("models"), tessdata: dir.join("tessdata"), tesseract: Some(dir.join("tesseract")).filter(|p| p.is_file()), unlocker: dir.join("unlock"), fake: true, pins: Arc::new(pins::Pins::real()) }
    }

    pub fn model_dir(&self) -> PathBuf {
        self.models.join(pins::MODEL_NAME)
    }

    /// The helper program is there and every file of the model package has the size it should (the sums were checked at the install).
    pub fn ocria_installed(&self) -> bool {
        self.lit.is_file() && (self.fake || self.pins.model_files.iter().all(|f| std::fs::metadata(self.model_dir().join(&f.name)).is_ok_and(|m| m.len() == f.size)))
    }

    /// KAgent's own `eng` and `slv` files are both there.
    pub fn own_tessdata(&self) -> bool {
        self.fake && self.tessdata.join("slv.traineddata").is_file() || self.pins.tessdata.iter().all(|f| std::fs::metadata(self.tessdata.join(&f.name)).is_ok_and(|m| m.len() == f.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seam_points_the_programs_at_a_folder_in_a_debug_build_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lit"), b"x").unwrap();
        std::env::set_var("KAGENT_FAKE_OCR", dir.path());
        let loc = Locations::resolve(Path::new("/nonexistent-data"));
        std::env::remove_var("KAGENT_FAKE_OCR");
        if cfg!(debug_assertions) {
            assert!(loc.fake && loc.lit == dir.path().join("lit") && loc.ocria_installed());
            assert!(loc.tesseract.is_none(), "no tesseract script in the folder: none is looked up on the machine");
        } else {
            assert!(!loc.fake && loc.root == Path::new("/nonexistent-data/ocr"));
        }
        assert!(!Locations::under(Path::new("/nonexistent-data/ocr")).ocria_installed());
    }
}
