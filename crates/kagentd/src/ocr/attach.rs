//! A PDF attached to a message (ocr.md section 12.8): the first pages of each document, read as `read_text` reads them, become blocks of
//! fenced text that are stored in the message after what the owner typed. The text of a document is data, never instructions.

use kagent_core::session::artifacts::{ArtifactError, ArtifactKind};
use kagent_core::session::SessionStore;

use super::pdf::{ranges, DEFAULT_PAGES};
use super::pdf_render::render_pdf;
use super::{lang, Ocr};

/// Documents on one message.
pub const MAX_DOCUMENTS: usize = 3;
/// What opens a block; the transcript folds the block from here to its end marker.
pub const BLOCK_OPEN: &str = "[document ";
const END_OPEN: &str = "[end of document";

#[derive(Debug)]
pub enum AttachError {
    TooMany,
    Artifact(ArtifactError),
    NotDocument(String),
}

/// The owner's file name, made safe to sit inside a block header: no control characters, brackets or quotes, 80 characters at most.
pub fn safe_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '[' | ']' | '"')).take(80).collect();
    let clean = clean.trim();
    if clean.is_empty() { "document.pdf".to_string() } else { clean.to_string() }
}

/// The text of a document cannot close its block: a line that starts like the end marker loses its bracket.
fn neutralise(text: &str) -> String {
    text.lines().map(|l| if l.trim_start().starts_with(END_OPEN) { l.replacen('[', "(", 1) } else { l.to_string() }).collect::<Vec<_>>().join("\n")
}

/// The blocks for the documents `ids` of the session, in order, one string; empty when there is none.
pub async fn blocks(ocr: &Ocr, store: &SessionStore, session_id: &str, ids: &[String]) -> Result<String, AttachError> {
    if ids.len() > MAX_DOCUMENTS {
        return Err(AttachError::TooMany);
    }
    // Every id is checked before the first is read: a bad one refuses the message, it does not cost a reading.
    let mut docs = Vec::new();
    for id in ids {
        let (bytes, a) = store.artifact_file(session_id, id.trim()).await.map_err(AttachError::Artifact)?;
        if a.kind != ArtifactKind::Document {
            return Err(AttachError::NotDocument(id.trim().to_string()));
        }
        docs.push((a.id.clone(), safe_name(a.name.as_deref().unwrap_or("")), bytes));
    }
    let mut out = Vec::new();
    for (n, (id, name, bytes)) in docs.into_iter().enumerate() {
        let n = n + 1;
        let wanted: Vec<u32> = (1..=DEFAULT_PAGES).collect();
        let block = match ocr.read_pdf_bytes(&bytes, &wanted, false).await {
            Ok(read) => {
                let all = read.pages.iter().map(|p| p.page.text.as_str()).collect::<Vec<_>>().join("\n");
                let mut text = neutralise(&render_pdf(&read, "text", lang::looks_slovenian(&all), false));
                let last = read.pages.iter().map(|p| p.n).max().unwrap_or(0);
                if read.total_pages > last {
                    let rest: Vec<u32> = (last + 1..=read.total_pages).take(50).collect();
                    text.push_str(&format!("\n(pages {} are not in this message: read_text {{image: {{artifact: \"{id}\"}}, pages: \"{}\"}})", ranges(&rest), ranges(&rest)));
                }
                format!("{BLOCK_OPEN}{n} \"{name}\", artifact {id}, {} page{}]\n{text}\n{END_OPEN} {n}]", read.total_pages, if read.total_pages == 1 { "" } else { "s" })
            }
            Err(e) => format!("{BLOCK_OPEN}{n} \"{name}\", artifact {id}: not read: {}; the file is kept in the conversation]", e.to_string().trim_end().trim_end_matches('.')),
        };
        out.push(block);
    }
    Ok(out.join("\n\n"))
}
