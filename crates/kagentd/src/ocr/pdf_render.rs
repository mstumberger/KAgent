//! The answer of `read_text` for a document (ocr.md section 12.2): the fence, which pages of how many were read, the pages behind their
//! separators, the cut at 12,000 characters on a page boundary with the next pages to ask for, and the low-confidence note.

use serde_json::json;

use super::pdf::{ranges, PdfPage, PdfRead, UNTRUSTED_DOC};
use super::lang;
use super::tool::MAX_CHARS;
use super::{engine_label, HARD_TO_READ};

/// Said of the pages that OCR read and whose text looks Slovenian: no second read with Tesseract for a document (ocr.md section 12.1).
pub fn slovenian_note(pages: &[u32]) -> String {
    let which = match pages {
        [one] => format!("page {one} was"),
        [a, b] => format!("pages {a} and {b} were"),
        many => format!("pages {} were", ranges(many)),
    };
    format!("{which} read by OCR and look{} Slovenian; a document is read by OCRia only, so \u{10d}, \u{161} and \u{17e} may be wrong there", if pages.len() == 1 { "s" } else { "" })
}

/// The pages the Slovenian note names: the pages read by OCR, when their text together looks Slovenian. A page of the text layer is never named.
pub fn slovenian_ocr_pages(read: &PdfRead) -> Vec<u32> {
    let ocr: Vec<&PdfPage> = read.pages.iter().filter(|p| p.ocr).collect();
    let text = ocr.iter().map(|p| p.page.text.as_str()).collect::<Vec<_>>().join("\n");
    if lang::looks_slovenian(&text) { ocr.iter().filter(|p| !p.page.text.trim().is_empty()).map(|p| p.n).collect() } else { Vec::new() }
}

fn text_of(p: &PdfPage, format: &str) -> String {
    let body = match (format, &p.page.markdown) {
        ("markdown", Some(md)) => md.as_str(),
        _ => p.page.text.as_str(),
    };
    if body.trim().is_empty() { "(no text on this page)".to_string() } else { body.trim().to_string() }
}

fn cut(text: &str, max: usize) -> (String, usize) {
    let n = text.chars().count();
    if n <= max {
        return (text.to_string(), 0);
    }
    (text.chars().take(max).collect(), n - max)
}

fn head(read: &PdfRead, slovenian: &[u32], asked: bool) -> String {
    let done: Vec<u32> = read.pages.iter().map(|p| p.n).collect();
    let mut out = format!("{UNTRUSTED_DOC}\nread by {} in {} ms: pages {} of {}", engine_label("ocria"), read.ms, ranges(&done), read.total_pages);
    // The default pages of a short document are not "missing": only pages the caller named are said.
    if asked && !read.missing.is_empty() {
        out.push_str(&format!(" (pages {} do not exist or could not be read)", ranges(&read.missing)));
    }
    if !slovenian.is_empty() {
        out.push_str(&format!("\n({})", slovenian_note(slovenian)));
    }
    out
}

fn tail(read: &PdfRead) -> String {
    let hard: Vec<String> = read.pages.iter().filter(|p| p.page.low_confidence).map(|p| p.n.to_string()).collect();
    if hard.is_empty() {
        String::new()
    } else {
        format!("\n({HARD_TO_READ}: page{} {})", if hard.len() == 1 { "" } else { "s" }, hard.join(", "))
    }
}

/// The note that names where to go on.
fn next_note(not_shown: &[u32]) -> String {
    let r = ranges(not_shown);
    format!("[... pages {r} not shown: ask for pages: {r}]")
}

/// `slovenian_pages`: `slovenian_ocr_pages(read)`. `asked`: the call named its pages (`pages`), so a page past the end is said.
pub fn render_pdf(read: &PdfRead, format: &str, slovenian_pages: &[u32], asked: bool) -> String {
    let head = head(read, slovenian_pages, asked);
    if format == "json" {
        return format!("{head}\n{}{}", json_body(read), tail(read));
    }
    let mut body = String::new();
    let mut used = 0usize;
    let mut shown = 0usize;
    let mut partial = None;
    for p in &read.pages {
        let section = format!("--- page {} ---\n{}", p.n, text_of(p, format));
        let len = section.chars().count() + if body.is_empty() { 0 } else { 2 };
        if used + len <= MAX_CHARS {
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(&section);
            used += len;
            shown += 1;
        } else {
            if shown == 0 {
                // The first page alone is too long: it is cut inside, and the note says so.
                let (kept, left) = cut(&section, MAX_CHARS);
                body = kept;
                partial = Some((p.n, left));
                shown = 1;
            }
            break;
        }
    }
    let mut out = format!("{head}\n{body}");
    if let Some((n, left)) = partial {
        out.push_str(&format!("\n[... {left} more characters of page {n} not shown]"));
    }
    let rest: Vec<u32> = read.pages.iter().skip(shown).map(|p| p.n).collect();
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(&next_note(&rest));
    }
    out.push_str(&tail(read));
    out
}

/// `{totalPages, read, pages: [{page, width, height, text, lines}], pagesNotShown}`: pages are cut as whole objects so the JSON stays valid;
/// the first page always stays, with its lines cut when it alone is too long.
fn json_body(read: &PdfRead) -> String {
    let one = |p: &PdfPage, keep: usize| {
        let lines: Vec<_> = p.page.lines.iter().take(keep).map(|l| json!({"text": l.text, "box": l.bbox, "confidence": (l.confidence * 1000.0).round() / 1000.0})).collect();
        json!({"page": p.n, "width": p.page.width, "height": p.page.height, "text": p.page.text, "lines": lines, "linesNotShown": p.page.lines.len().saturating_sub(keep)})
    };
    let mut pages = Vec::new();
    let mut used = 0usize;
    for p in &read.pages {
        let mut keep = p.page.lines.len();
        let mut obj = one(p, keep);
        if pages.is_empty() {
            while obj.to_string().len() > MAX_CHARS && keep > 0 {
                keep /= 2;
                obj = one(p, keep);
            }
        } else if used + obj.to_string().len() > MAX_CHARS {
            break;
        }
        used += obj.to_string().len();
        pages.push(obj);
    }
    let rest: Vec<u32> = read.pages.iter().skip(pages.len()).map(|p| p.n).collect();
    let done: Vec<u32> = read.pages.iter().map(|p| p.n).collect();
    let mut body = json!({"totalPages": read.total_pages, "read": ranges(&done), "pages": pages});
    if !rest.is_empty() {
        body["pagesNotShown"] = json!(ranges(&rest));
        body["next"] = json!(format!("ask for pages: {}", ranges(&rest)));
    }
    serde_json::to_string_pretty(&body).unwrap_or_default()
}
