//! `read_text` on an office document (office-documents.md): a file that is a zip with a document of a kind the reader offers. A compound file
//! (an encrypted OOXML file or an old binary one) is refused with a plain sentence. Everything else goes on.

use kagent_core::safety::shown;
use kagent_core::tool::{ToolContext, ToolOutput};
use tokio::io::AsyncReadExt;

use super::super::office::{read_office, MAX_CHARS};
use super::super::office_pkg::CFB_MAGIC;
use super::super::office_zip::is_zip;
use super::super::pdf::{parse_pages, MAX_PDF_BYTES, UNTRUSTED_DOC};
use super::{credential_refusal, expand, Deps, Input, ReadText};

/// Sheets or slides named in one call (office-documents.md section 4).
const MAX_SECTIONS: usize = 200;

impl ReadText {
    /// `Some` when the source is an office document (read, or refused with the reason); `None` for anything else.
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
        // The file's name and path are made plain like everything else from outside: a downloaded name can hold a line break.
        let name = shown(&std::path::Path::new(&real).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), false);
        let mut head = Vec::with_capacity(8);
        let f = tokio::fs::File::open(&real).await.ok()?;
        f.take(8).read_to_end(&mut head).await.ok()?;
        if head.starts_with(&CFB_MAGIC) {
            let what = format!("{name} is a password-protected Office file or an old binary one (.doc, .xls, .ppt): KAgent does not read it");
            return Some(ToolOutput::not_done(&what, "save it without a password as docx, xlsx or pptx"));
        }
        if !is_zip(&head) {
            return None;
        }
        if meta.len() as usize > MAX_PDF_BYTES {
            return Some(ToolOutput::not_done(&format!("{} is {} MB; the limit for a document is 40 MB", shown(&path, false), meta.len() / (1024 * 1024)), "use a smaller file"));
        }
        let wanted = match input.pages.as_deref().map(parse_pages) {
            Some(Ok(p)) if p.len() > MAX_SECTIONS => {
                return Some(ToolOutput::not_done(&format!("{} sheets or slides asked for; the limit is {MAX_SECTIONS} in one call", p.len()), "ask for at most 200 sheets or slides at a time"));
            }
            Some(Ok(p)) => Some(p),
            Some(Err(e)) => return Some(ToolOutput::not_done(&e, "give pages like \"1-5,8\"")),
            None => None,
        };
        // The size was checked from the metadata; the read itself stops one byte past the limit, so a file that grows meanwhile is refused.
        let mut bytes = Vec::new();
        tokio::fs::File::open(&real).await.ok()?.take(MAX_PDF_BYTES as u64 + 1).read_to_end(&mut bytes).await.ok()?;
        if bytes.len() > MAX_PDF_BYTES {
            return Some(ToolOutput::not_done(&format!("{} grew past 40 MB while it was read; the limit for a document is 40 MB", shown(&path, false)), "use a smaller file"));
        }
        let read = tokio::task::spawn_blocking(move || read_office(&bytes, wanted.as_deref())).await.ok()?;
        match read {
            Ok(None) => None,
            // The reader's words can name parts of the file: they come after the fence, on one line, at most 2,000 characters.
            Err(e) => {
                let said: String = shown(&e, false).chars().take(2_000).collect();
                Some(ToolOutput::not_done(&format!("{UNTRUSTED_DOC} the reader refused the file: {said}"), "tell the owner what the reader said; do not try to read the document another way"))
            }
            Ok(Some(doc)) => {
                if input.pages.is_some() && matches!(doc.kind, "docx" | "odt") {
                    return Some(ToolOutput::not_done(&format!("pages is for a PDF; a {} document has no fixed pages", doc.kind), "leave pages out"));
                }
                let chars = doc.text.chars().count();
                let note = if doc.cut { format!(", cut at {MAX_CHARS} characters: the rest is not read") } else { String::new() };
                let body = if doc.text.is_empty() { "(the document has no text)".to_string() } else { doc.text };
                let notes: String = doc.notes.iter().map(|n| format!("\n{n}")).collect();
                Some(ToolOutput::ok(format!("{UNTRUSTED_DOC}\n{name}: {} {}, {chars} characters{note}{notes}\n\n{body}", doc.kind, doc.what)))
            }
        }
    }
}
