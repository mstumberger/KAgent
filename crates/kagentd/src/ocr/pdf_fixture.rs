//! A two-page PDF made by hand for the tests (ocr.md section 12.7): page 1 has a text layer (Helvetica), page 2 is a picture of a terminal
//! with no text at all, so the second page can only be read by OCR. No library and no tool: the bytes of the objects and the xref table.

use std::path::Path;

/// The words of page 1.
pub const PAGE1: &str = "Quarterly report: the invoice total is 1234 euro";

fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for a in at {
        out.extend_from_slice(format!("{a:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn stream(dict: &str, body: &[u8]) -> Vec<u8> {
    let mut v = format!("<< {dict} /Length {} >>\nstream\n", body.len()).into_bytes();
    v.extend_from_slice(body);
    v.extend_from_slice(b"\nendstream");
    v
}

/// The two pages; the picture of page 2 is the bench image `terminal_01.png` as raw RGB.
pub fn two_page_pdf(image: &Path) -> Vec<u8> {
    let rgb = image::open(image).expect("the bench image").to_rgb8();
    let (w, h) = rgb.dimensions();
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_vec(),
        stream("", format!("BT /F1 18 Tf 72 700 Td ({PAGE1}) Tj ET").as_bytes()),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /XObject << /Im1 8 0 R >> >> >>".to_vec(),
        stream("", format!("q {w} 0 0 {h} 46 400 cm /Im1 Do Q").as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8"), rgb.as_raw()),
    ])
}

/// A PDF that is only a header: enough for the tests that never reach the real reader.
pub fn stub() -> Vec<u8> {
    b"%PDF-1.4\n% a stand-in\n%%EOF\n".to_vec()
}
