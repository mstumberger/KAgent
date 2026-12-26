//! Where the helper programs and their files are (ocr.md section 10.3), and the test seam `KAGENT_FAKE_OCR`. The helper PROGRAM stays in
//! `<data>/ocr`; the model package and the language data are model files and live in the models folder, `<models>/kagent/ocr/models` and
//! `<models>/kagent/ocr/tessdata` (models-folder.md section 4), always asked of its guard. The seam and the tests that set `fake` use the
//! fixed folders `models` and `tessdata` instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::pins;
use crate::local_models::root::ModelsLink;
use kagent_core::models_folder::Want;

/// The two folders of model files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// The OCR model package (`LITEPARSE_MODEL_DIR`).
    Models,
    /// KAgent's own Tesseract language data (`TESSDATA_PREFIX`).
    Tessdata,
}

impl Dir {
    /// Below `<models>/kagent/`.
    pub fn rel(self) -> &'static str {
        match self {
            Dir::Models => "ocr/models",
            Dir::Tessdata => "ocr/tessdata",
        }
    }
}

/// The paths of the OCR files. `fake` marks the test seam: the model and the language data count as installed.
#[derive(Debug, Clone)]
pub struct Locations {
    /// `<data>/ocr`.
    pub root: PathBuf,
    pub lit: PathBuf,
    /// `LITEPARSE_MODEL_DIR` when `fake` (the seam and the tests); otherwise the folder is `<models>/kagent/ocr/models`.
    pub models: PathBuf,
    /// KAgent's own language files when `fake`; otherwise `<models>/kagent/ocr/tessdata`. Tesseract's own data is used when the system
    /// has `slv`.
    pub tessdata: PathBuf,
    /// The models folder (attached when the daemon connects the downloads).
    pub folder: ModelsLink,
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
            folder: ModelsLink::default(),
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
        Self { root: dir.to_path_buf(), lit: dir.join("lit"), models: dir.join("models"), tessdata: dir.join("tessdata"), folder: ModelsLink::default(), tesseract: Some(dir.join("tesseract")).filter(|p| p.is_file()), unlocker: dir.join("unlock"), fake: true, pins: Arc::new(pins::Pins::real()) }
    }

    /// The folder where `which` is, when it can be known: the fixed one (`fake`), or `<models>/kagent/<rel>` when the models folder is
    /// ready. Nothing is made, nothing is opened: for "is it there" and for the places that make it.
    pub fn path_of(&self, which: Dir) -> Result<PathBuf, String> {
        if self.fake {
            return Ok(if which == Dir::Models { self.models.clone() } else { self.tessdata.clone() });
        }
        Ok(self.folder.models_root()?.path().join("kagent").join(which.rel()))
    }

    /// The folder handed to a program (`LITEPARSE_MODEL_DIR`, `TESSDATA_PREFIX`): asked of the models folder's guard, by its real path;
    /// an error when the folder is not ready or the package is not there.
    pub fn models_root(&self, which: Dir) -> Result<PathBuf, String> {
        if self.fake {
            return self.path_of(which);
        }
        let root = self.folder.models_root()?;
        let dir = root.admit(&root.path().join("kagent").join(which.rel()), Want::Folder).map_err(|r| r.to_string())?.real;
        // The program opens the files in the folder by name: each file the pins name is admitted too, so a link in the folder that
        // points out of the models folder fails here instead of being followed by the program (fix round S4).
        let named: Vec<PathBuf> = match which {
            Dir::Models => self.pins.model_files.iter().map(|f| dir.join(pins::MODEL_NAME).join(&f.name)).collect(),
            Dir::Tessdata => self.pins.tessdata.iter().map(|f| dir.join(&f.name)).collect(),
        };
        for f in named {
            root.admit(&f, Want::File).map_err(|r| r.to_string())?;
        }
        Ok(dir)
    }

    pub fn model_dir(&self) -> Result<PathBuf, String> {
        Ok(self.path_of(Dir::Models)?.join(pins::MODEL_NAME))
    }

    /// The helper program is there and every file of the model package has the size it should (the sums were checked at the install).
    /// A models folder that is not ready means not installed: nothing is loaded.
    pub fn ocria_installed(&self) -> bool {
        self.lit.is_file() && (self.fake || self.model_dir().is_ok_and(|dir| self.pins.model_files.iter().all(|f| std::fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.len() == f.size))))
    }

    /// KAgent's own `eng` and `slv` files are both there.
    pub fn own_tessdata(&self) -> bool {
        let Ok(dir) = self.path_of(Dir::Tessdata) else { return false };
        self.fake && dir.join("slv.traineddata").is_file() || self.pins.tessdata.iter().all(|f| std::fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.len() == f.size))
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

    /// The guard branch that `fake` locations never run (fix round S4, S14): not ready, the admitted real path, a link inside.
    #[test]
    fn the_folder_handed_to_a_program_is_asked_of_the_guard_with_every_file_the_pins_name() {
        let t = tempfile::tempdir().unwrap();
        let models = t.path().join("models");
        let mut loc = Locations::under(&t.path().join("data/ocr"));
        loc.pins = Arc::new(pins::Pins { tessdata: vec![pins::Pin::new("eng.traineddata", 3, "x"), pins::Pin::new("slv.traineddata", 3, "x")], ..pins::Pins::real() });
        let no = loc.models_root(Dir::Tessdata).unwrap_err();
        assert!(no.contains("not ready yet"), "no folder attached: {no}");
        std::fs::create_dir_all(models.join("kagent/ocr/tessdata")).unwrap();
        loc.folder = ModelsLink::at(&models);
        let dir = models.join("kagent/ocr/tessdata");
        std::fs::write(dir.join("eng.traineddata"), b"ENG").unwrap();
        let e = loc.models_root(Dir::Tessdata).unwrap_err();
        assert!(e.contains("slv.traineddata"), "a named file that is not there: {e}");
        let outside = t.path().join("theirs.traineddata");
        std::fs::write(&outside, b"SLV").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("slv.traineddata")).unwrap();
        let e = loc.models_root(Dir::Tessdata).unwrap_err();
        assert!(e.contains("slv.traineddata") && e.contains("outside"), "a link out of the folder is refused before the program runs: {e}");
        std::fs::remove_file(dir.join("slv.traineddata")).unwrap();
        std::fs::write(dir.join("slv.traineddata"), b"SLV").unwrap();
        assert_eq!(loc.models_root(Dir::Tessdata).unwrap(), std::fs::canonicalize(&dir).unwrap(), "the admitted real path");
    }
}
