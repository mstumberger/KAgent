//! `read_text` on a docx or an odt (ocr.md section 12.9): a file that is a zip with a text document in it. Everything else goes on.

use kagent_core::tool::{ToolContext, ToolOutput};
use tokio::io::AsyncReadExt;

use super::super::office::{read_office, MAX_CHARS};
use super::super::office_zip::is_zip;
use super::super::pdf::{MAX_PDF_BYTES, UNTRUSTED_DOC};
use super::{credential_refusal, expand, Deps, Input, ReadText};

impl ReadText {
    /// `Some` when the source is a docx or an odt (read, or refused with the reason); `None` for anything else.
    pub(super) async fn maybe_office(&self, _deps: &Deps, input: &Input, _ctx: &ToolContext) -> Option<ToolOutput> {
        let src = &input.image;
        if src.screen == Some(true) || src.image.is_some() || src.artifact.is_some() {
            return None;
        }
        let path = expand(src.file.as_deref()?.trim());
        if path.is_empty() {
            return None;
        }
        // The same rule as the images and read_file, on the name and on the real place it leads to, before the file is opened.
        let real = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.clone());
        if (self.credential)(&path) || (self.credential)(&real) {
            return Some(credential_refusal(&path));
        }
        let meta = tokio::fs::metadata(&real).await.ok().filter(|m| m.is_file())?;
        let mut head = [0u8; 4];
        let mut f = tokio::fs::File::open(&real).await.ok()?;
        if f.read_exact(&mut head).await.is_err() || !is_zip(&head) {
            return None;
        }
        if meta.len() as usize > MAX_PDF_BYTES {
            return Some(ToolOutput::not_done(&format!("{path} is {} MB; the limit for a document is 40 MB", meta.len() / (1024 * 1024)), "use a smaller file"));
        }
        let bytes = tokio::fs::read(&real).await.ok()?;
        let read = tokio::task::spawn_blocking(move || read_office(&bytes)).await.ok()?;
        match read {
            Ok(None) => None,
            Err(e) => Some(ToolOutput::not_done(&e, "tell the owner what the reader said; do not try to read the document another way")),
            Ok(Some(doc)) => {
                if input.pages.is_some() {
                    return Some(ToolOutput::not_done(&format!("pages is for a PDF; a {} document has no fixed pages", doc.kind), "leave pages out"));
                }
                let name = std::path::Path::new(&real).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let chars = doc.text.chars().count();
                let note = if doc.cut { format!(", cut at {MAX_CHARS} characters: the rest is not read") } else { String::new() };
                let body = if doc.text.is_empty() { "(the document has no text)".to_string() } else { doc.text };
                Some(ToolOutput::ok(format!("{UNTRUSTED_DOC}\n{name}: {} document, {chars} characters{note}\n\n{body}", doc.kind)))
            }
        }
    }
}
