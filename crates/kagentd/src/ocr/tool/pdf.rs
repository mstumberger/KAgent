//! `read_text` on a document (ocr.md section 12.1): a file or an artifact that is a PDF. Everything else goes on as an image.

use std::path::PathBuf;

use kagent_core::session::artifacts::ArtifactKind;
use kagent_core::tool::{ToolContext, ToolOutput};
use tokio::io::AsyncReadExt;

use super::super::pdf::{self as docs, needs_password, PdfRead, DEFAULT_PAGES, MAX_PAGES, MAX_PDF_BYTES};
use super::super::password::TRIES;
use super::super::unlocking::{TempCopy, Unlocked};
use super::super::pdf_render::render_pdf;
use super::super::{lang, OcrError};
use super::{credential_refusal, expand, not_done_of, Deps, Input, ReadText};

enum Doc {
    Path(PathBuf),
    /// The bytes and the name the card shows.
    Bytes(Vec<u8>, String),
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
                    Ok((bytes, _)) => Doc::Bytes(bytes, a.name.clone().unwrap_or_else(|| a.id.clone())),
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
                Doc::Bytes(b, _) => deps.ocr.read_pdf_bytes(b, &wanted, markdown).await,
            } } => r,
            () = ctx.cancel.cancelled() => return ToolOutput::not_done("the owner stopped the call", "ask what to do instead"),
        };
        let read = match read {
            Err(e) if needs_password(&e) => match self.with_password(deps, &doc, &wanted, markdown, ctx).await {
                Ok(r) => Ok(r),
                Err(out) => return out,
            },
            other => other,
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

/// Not in a window chat: where the owner types the password.
pub const IN_THE_WINDOW: &str = "The PDF has a password, and the owner types it only in KAgent's window: tell the owner to open it in the window and ask there for it to be read.";
/// The owner cancelled the card or did not answer it.
pub const NOT_GIVEN: &str = "The owner did not give the password of the PDF (the card was cancelled or not answered), so it was not read.";
/// Three wrong passwords.
pub const WRONG_THRICE: &str = "The password of the PDF was wrong 3 times, so it was not read.";

impl ReadText {
    /// The PDF needs its password (ocr.md section 12.10): in a conversation of the window the owner types it on a card, at most three
    /// tries; the password goes from the card to the unlock helper and is dropped when this call ends.
    async fn with_password(&self, deps: &Deps, doc: &Doc, wanted: &[u32], markdown: bool, ctx: &ToolContext) -> Result<PdfRead, ToolOutput> {
        // A call of the live voice model (or of an outside agent) runs unscoped: no card from there either.
        let in_window = !kagent_core::content_rule::unscoped()
            && matches!(deps.sessions.meta(&ctx.session_id).await, Ok(m) if m.origin == kagent_core::session::SessionOrigin::Chat && m.parent.is_none());
        if !in_window {
            return Err(ToolOutput::not_done(IN_THE_WINDOW, "do not ask for the password and do not try to read the document another way"));
        }
        // The bytes of an artifact go to a file of the working folder for the helper, removed at the end.
        let (path, name, _held) = match doc {
            Doc::Path(p) => (p.clone(), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), None),
            Doc::Bytes(b, name) => {
                let dir = deps.ocr.loc.root.join("tmp");
                let file = TempCopy(dir.join(format!("locked-{}.pdf", uuid::Uuid::new_v4().simple())));
                if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file.0, b)).is_err() {
                    return Err(ToolOutput::not_done("the document could not be written for the reader", "tell the owner"));
                }
                (file.0.clone(), name.clone(), Some(file))
            }
        };
        let stop = || ToolOutput::not_done("the owner stopped the call", "ask what to do instead");
        tracing::info!("read_text: the PDF needs its password; the owner is asked on a card in the window");
        for attempt in 1..=TRIES {
            let Some(secret) = deps.ocr.passwords.ask(&ctx.session_id, &name, attempt, &ctx.cancel).await else {
                return Err(if ctx.cancel.is_cancelled() { stop() } else { ToolOutput::not_done(NOT_GIVEN, "do not ask for the password in the chat; the owner can ask again for the document to be read") });
            };
            let unlocked = deps.ocr.unlock_pdf(&path, &secret).await;
            drop(secret);
            match unlocked {
                Unlocked::Wrong => continue,
                Unlocked::Failed(e) => return Err(ToolOutput::not_done(&e.to_string(), "tell the owner what the reader said; do not try to read the document another way")),
                Unlocked::Copy(copy) => {
                    let read = tokio::select! {
                        r = deps.ocr.read_pdf(&copy.0, wanted, markdown) => r,
                        () = ctx.cancel.cancelled() => return Err(stop()),
                    };
                    return read.map_err(|e| ToolOutput::not_done(&e.to_string(), "tell the owner what the reader said; do not try to read the document another way"));
                }
            }
        }
        Err(ToolOutput::not_done(WRONG_THRICE, "do not ask for the password in the chat; the owner can ask again for the document to be read"))
    }
}
