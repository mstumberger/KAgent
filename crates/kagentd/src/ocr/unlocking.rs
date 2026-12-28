//! Reading a PDF with a password (ocr.md section 12.10): the owner types it on a card of the window, the helper `kagentd pdf-unlock`
//! gets it on standard input and writes a copy without it (0600, in `<data>/ocr/tmp`), `lit` reads the copy, and the copy is removed.
//! The password is never on a command line, in the environment, a log, an event, an error text or the answer to the model.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::password::Secret;
use super::run::{Program, RunError};
use super::unlock::{DAMAGED, LIBRARY, WRONG};
use super::{Ocr, OcrError};

/// The helper takes at most this long.
const LIMIT: Duration = Duration::from_secs(30);

/// What one try of the unlock helper gave.
pub enum Unlocked {
    /// The copy without the password: read it, then drop this (which removes it).
    Copy(TempCopy),
    Wrong,
    Failed(OcrError),
}

/// A file removed when it is dropped.
pub struct TempCopy(pub PathBuf);

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Ocr {
    /// `libpdfium.so`, which ships beside `lit`.
    fn pdfium(&self) -> PathBuf {
        self.loc.lit.parent().map(|d| d.join("libpdfium.so")).unwrap_or_else(|| PathBuf::from("libpdfium.so"))
    }

    /// One try: the helper opens `file` with `password` and writes a copy without it.
    pub async fn unlock_pdf(&self, file: &Path, password: &Secret) -> Unlocked {
        let dir = self.loc.root.join("tmp");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Unlocked::Failed(OcrError::Failed(format!("the working folder {} could not be made ({})", dir.display(), e.kind())));
        }
        let copy = TempCopy(dir.join(format!("open-{}.pdf", uuid::Uuid::new_v4().simple())));
        let program = Program::new(&self.loc.unlocker).arg("pdf-unlock").arg(self.pdfium()).arg(file).arg(&copy.0);
        match program.run_with_input(password.bytes(), LIMIT, 4096).await {
            Ok(_) if copy.0.is_file() => Unlocked::Copy(copy),
            Ok(_) => Unlocked::Failed(OcrError::Failed("the document could not be opened with the password (no copy was written)".into())),
            Err(RunError::Exit(Some(WRONG), _)) => Unlocked::Wrong,
            Err(RunError::Exit(Some(DAMAGED), _)) => Unlocked::Failed(OcrError::Failed("the PDF is damaged and could not be opened with the password".into())),
            Err(RunError::Exit(Some(LIBRARY), _)) => Unlocked::Failed(OcrError::NotInstalled("the PDF library of OCRia (libpdfium.so beside lit) could not be used: install OCRia again in Settings -> Models -> Text from images".into())),
            // Only the code: what the helper said is not passed on.
            Err(RunError::Exit(code, _)) => Unlocked::Failed(OcrError::Failed(format!("the document could not be opened with the password (exit {})", code.map_or("?".into(), |c| c.to_string())))),
            Err(e) => Unlocked::Failed(OcrError::Failed(format!("the document could not be opened with the password ({e})"))),
        }
    }
}

/// Removes what a call left in `<data>/ocr/tmp` when KAgent stopped in the middle of it: the locked and the unlocked copies of a PDF
/// with a password, and the document bytes written for the reader. Called at the start, before any call runs.
pub fn clean_leftovers(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root.join("tmp")) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["open-", "locked-", "read-"].iter().any(|p| name.starts_with(p)) && name.ends_with(".pdf") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
