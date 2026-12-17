//! `read_text` on a document (ocr.md section 12.1): a file or an artifact that is a PDF. Everything else goes on as an image.

use std::path::PathBuf;

use kagent_core::session::artifacts::ArtifactKind;
use kagent_core::tool::{ToolContext, ToolOutput};
use tokio::io::AsyncReadExt;

use super::super::pdf::{self as docs, DEFAULT_PAGES, MAX_PAGES, MAX_PDF_BYTES};
use super::super::pdf_render::render_pdf;
use super::super::{lang, OcrError};
use super::{credential_refusal, expand, not_done_of, Deps, Input, ReadText};

enum Doc {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

impl ReadText {
    /// `Some` when the source is a PDF (read, or refused with the reason); `None` for anything else, which is read as an image.
    pub(super) async fn maybe_pdf(&self, deps: &Deps, input: &Input, format: &str, ctx: &ToolContext) -> Option<ToolOutput> {
        let src = &input.image;
        if src.screen == Some(true) || src.image.is_some() || src.artifact.is_some() == src.file.is_some() {
            return None;
        }
        let doc = match (&src.artifact, &src.file) {
            (Some(id), _) => match deps.sessions.artifact_ref(&ctx.session_id, id.trim()).await {
                Ok(a) if a.kind == ArtifactKind::Document => match deps.sessions.artifact_file(&ctx.session_id, id.trim()).await {
                    Ok((bytes, _)) => Doc::Bytes(bytes),
                    Err(_) => return Some(ToolOutput::not_done(&format!("no document {} in this conversation", id.trim()), "use the id of a PDF artifact of this conversation")),
                },
                _ => return None,
            },
            (_, Some(file)) => {
                let path = expand(file.trim());
                if path.is_empty() {
                    return None;
                }
                // The same rule as the images and read_file, on the name and on the real place it leads to, before the file is opened.
                let real = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.clone());
                if (self.credential)(&path) || (self.credential)(&real) {
                    return Some(credential_refusal(&path));
                }
                let meta = tokio::fs::metadata(&real).await.ok().filter(|m| m.is_file())?;
                let mut head = [0u8; 5];
                let mut f = tokio::fs::File::open(&real).await.ok()?;
                if f.read_exact(&mut head).await.is_err() || !kagent_core::session::artifacts::is_pdf(&head) {
                    return None;
                }
                if meta.len() as usize > MAX_PDF_BYTES {
                    return Some(ToolOutput::not_done(&format!("{path} is {} MB; the limit for a document is 40 MB", meta.len() / (1024 * 1024)), "use a smaller file, or split it"));
                }
                Doc::Path(PathBuf::from(real))
            }
            _ => return None,
        };
        Some(self.read_document(deps, doc, input.pages.as_deref(), format, ctx).await)
    }

    async fn read_document(&self, deps: &Deps, doc: Doc, pages: Option<&str>, format: &str, ctx: &ToolContext) -> ToolOutput {
        let wanted = match pages {
            Some(spec) => match docs::parse_pages(spec) {
                Ok(p) => p,
                Err(e) => return ToolOutput::not_done(&e, "give pages like \"1-5,8\""),
            },
            None => (1..=DEFAULT_PAGES).collect(),
        };
        if wanted.len() > MAX_PAGES {
            return ToolOutput::not_done(&format!("{} pages asked for; the limit is {MAX_PAGES} in one call", wanted.len()), "ask for at most 50 pages at a time, for example pages: 1-50, then pages: 51-100");
        }
        let markdown = format == "markdown";
        let read = tokio::select! {
            r = async { match &doc {
                Doc::Path(p) => deps.ocr.read_pdf(p, &wanted, markdown).await,
                Doc::Bytes(b) => deps.ocr.read_pdf_bytes(b, &wanted, markdown).await,
            } } => r,
            () = ctx.cancel.cancelled() => return ToolOutput::not_done("the owner stopped the call", "ask what to do instead"),
        };
        match read {
            Ok(r) => {
                let all = r.pages.iter().map(|p| p.page.text.as_str()).collect::<Vec<_>>().join("\n");
                ToolOutput::ok(render_pdf(&r, format, lang::looks_slovenian(&all), pages.is_some()))
            }
            Err(OcrError::NotInstalled(m)) => not_done_of(&OcrError::NotInstalled(m)),
            Err(e) => ToolOutput::not_done(&e.to_string(), "tell the owner what the reader said; do not try to read the document another way"),
        }
    }
}
