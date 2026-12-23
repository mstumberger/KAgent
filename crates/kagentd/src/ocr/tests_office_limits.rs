//! The package rules shared by every office reader (office-documents.md sections 4 and 6): names, case, the budget, passwords, macros and
//! embedded objects, the default limits. Each hostile zip is built here from bytes.

use serde_json::json;

use super::office::{read_package, OfficeText};
use super::office_pkg::{Limits, Notes, CFB_MAGIC};
use super::office_zip::{Budget, Zip, MAX_TOTAL_BYTES};
use super::testzip::{zip_of, zip_parts, ZipPart};
use super::tests_tool::{rig, run};

const DOC: &[u8] = b"<w:document><w:body><w:p><w:r><w:t>words</w:t></w:r></w:p></w:body></w:document>";

fn any(bytes: &[u8]) -> Result<Option<OfficeText>, String> {
    read_package(bytes, &Limits::DEFAULT, None, |_| true)
}

fn named(names: &[&[u8]]) -> Vec<u8> {
    zip_parts(&names.iter().map(|n| ZipPart { name: n.to_vec(), ..ZipPart::new("x", DOC, true) }).collect::<Vec<_>>())
}

#[test]
fn two_names_equal_but_for_case_are_refused() {
    let err = any(&named(&[b"word/document.xml", b"WORD/Document.xml"])).unwrap_err();
    assert!(err.contains("word/document.xml and WORD/Document.xml, which are the same part"), "{err}");
    // Far apart in the directory too, and before any part is read.
    let err = Zip::open(&named(&[b"a.xml", b"word/document.xml", b"b.xml", b"A.XML"])).err().unwrap();
    assert!(err.contains("same part"), "{err}");
    assert!(any(&named(&[b"word/document.xml", b"word/document.xml"])).unwrap_err().contains("twice"));
}

#[test]
fn a_name_with_dot_dot_a_leading_slash_a_backslash_a_nul_or_a_drive_is_refused() {
    for bad in [&b"../word/document.xml"[..], b"word/../../etc/passwd", b"/word/document.xml", b"word\\document.xml", b"word/doc\0ument.xml", b"C:/word/document.xml", b"word/.."] {
        let zip = named(&[b"word/document.xml", bad]);
        let err = any(&zip).unwrap_err();
        assert!(err.contains("an entry named outside the document"), "{}: {err}", String::from_utf8_lossy(bad));
    }
    // A dot in a name is not a dot segment.
    assert!(any(&named(&[b"word/document.xml", b"word/..x/a..b.xml"])).unwrap().is_some());
}

#[test]
fn a_part_is_found_whatever_its_case() {
    let doc = any(&named(&[b"Word/Document.xml"])).unwrap().unwrap();
    assert_eq!((doc.kind, doc.text.as_str()), ("docx", "words"));
}

#[test]
fn the_total_budget_stops_the_third_part() {
    let part = vec![b'a'; 1536];
    let zip = zip_of(&[("one.xml", part.clone(), true), ("two.xml", part.clone(), true), ("three.xml", part.clone(), true), ("four.xml", b"x".to_vec(), false)]);
    let zip = Zip::open(&zip).unwrap();
    let limits = Limits { total_bytes: 3 * 1024, ..Limits::DEFAULT };
    let mut budget = Budget::new(limits.total_bytes);
    assert_eq!(zip.read_counted("one.xml", 1 << 20, &mut budget).unwrap().map(|b| b.len()), Some(1536));
    assert_eq!(zip.read_counted("two.xml", 1 << 20, &mut budget).unwrap().map(|b| b.len()), Some(1536));
    assert_eq!(zip.read_counted("three.xml", 1 << 20, &mut budget).unwrap(), None, "the third does not fit");
    assert_eq!(zip.read_counted("four.xml", 1 << 20, &mut budget).unwrap(), None, "and nothing after it is read, even a small one");
    assert_eq!(budget.first_skipped.as_deref(), Some("three.xml"));
    let mut notes = Notes::default();
    notes.budget(budget.first_skipped.as_deref(), &limits);
    assert_eq!(notes.lines(), ["(three.xml and what follows: not read: the parts of one document inflate to at most 3 KB)"]);
    // A document whose only part does not fit says so instead of reading it.
    let doc = read_package(&named(&[b"word/document.xml"]), &Limits { total_bytes: 10, ..Limits::DEFAULT }, None, |_| true).unwrap().unwrap();
    assert_eq!(doc.text, "");
    assert!(doc.notes.iter().any(|n| n.contains("word/document.xml and what follows: not read")), "{:?}", doc.notes);
}

fn odt(manifest: &str) -> Vec<u8> {
    zip_of(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text".to_vec(), false),
        ("META-INF/manifest.xml", manifest.as_bytes().to_vec(), true),
        ("content.xml", b"<office:document-content><office:body><office:text><text:p>hello</text:p></office:text></office:body></office:document-content>".to_vec(), true),
    ])
}

#[test]
fn an_odt_whose_manifest_marks_encryption_is_refused_as_password_protected() {
    // From documentation, not recorded (ODF 1.3 Part 2: an encrypted entry has a manifest:encryption-data child).
    let enc = "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\">\
        <manifest:encryption-data manifest:checksum-type=\"SHA1/1K\"><manifest:algorithm manifest:algorithm-name=\"Blowfish CFB\"/></manifest:encryption-data></manifest:file-entry></manifest:manifest>";
    let err = any(&odt(enc)).unwrap_err();
    assert!(err.contains("password-protected"), "{err}");
    // A plain manifest reads; a manifest with a DTD refuses the file like any part.
    let plain = "<manifest:manifest><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>";
    assert_eq!(any(&odt(plain)).unwrap().unwrap().text, "hello");
    assert!(any(&odt("<!DOCTYPE m><manifest:manifest/>")).unwrap_err().contains("DTD"));
}

#[tokio::test]
async fn a_compound_file_named_docx_gets_the_password_sentence() {
    let r = rig(None).await;
    let mut cfb = CFB_MAGIC.to_vec();
    cfb.extend(std::iter::repeat_n(0u8, 4096));
    for name in ["secret.docx", "budget.xlsx", "old.doc"] {
        let path = r.dir.path().join(name);
        std::fs::write(&path, &cfb).unwrap();
        let out = run(&r, json!({"image": {"file": path}})).await;
        assert!(out.content.contains(&format!("{name} is a password-protected Office file or an old binary one")), "{}", out.content);
        assert!(out.content.contains("save it without a password"), "{}", out.content);
    }
}

#[test]
fn macro_and_embedded_parts_are_counted_and_never_inflated() {
    // Their data is not a deflate stream at all: inflating any of them would fail, so a document that reads proves they were not touched.
    let junk = |name: &str| ZipPart { packed: Some(b"\xff\xff\xff not deflate".to_vec()), ..ZipPart::new(name, &[b'x'; 64], true) };
    let docm = zip_parts(&[
        ZipPart::new("word/document.xml", DOC, true),
        junk("word/vbaProject.bin"),
        junk("word/embeddings/oleObject1.bin"),
        junk("word/embeddings/Microsoft_Excel_Worksheet.xlsx"),
    ]);
    let doc = any(&docm).unwrap().unwrap();
    assert_eq!(doc.text, "words");
    assert_eq!(doc.notes, ["(macros are in the file: not read and never run)", "(2 embedded objects: not opened)"]);
    let zip = Zip::open(&docm).unwrap();
    for part in ["word/vbaProject.bin", "WORD/EMBEDDINGS/oleObject1.bin"] {
        let err = zip.read(part, 1 << 20).unwrap_err();
        assert!(err.contains("never read"), "{part}: {err}");
    }
    // An odt with Basic macros and an embedded object (a folder of parts, counted once).
    let odt = zip_parts(&[
        ZipPart::new("mimetype", b"application/vnd.oasis.opendocument.text", false),
        ZipPart::new("content.xml", b"<office:text><text:p>hi</text:p></office:text>", true),
        junk("Basic/Standard/Module1.xml"),
        junk("Object 1/content.xml"),
        junk("Object 1/styles.xml"),
    ]);
    let doc = any(&odt).unwrap().unwrap();
    assert_eq!(doc.text, "hi");
    assert_eq!(doc.notes, ["(macros are in the file: not read and never run)", "(1 embedded object: not opened)"]);
}

#[tokio::test]
async fn the_tool_prints_the_notes_after_the_header() {
    let r = rig(None).await;
    let path = r.dir.path().join("m.docm");
    std::fs::write(&path, zip_of(&[("word/document.xml", DOC.to_vec(), true), ("word/vbaProject.bin", b"x".to_vec(), false)])).unwrap();
    let out = run(&r, json!({"image": {"file": path}})).await;
    assert!(out.content.contains("m.docm: docx document, 5 characters\n(macros are in the file: not read and never run)\n\nwords"), "{}", out.content);
}

#[test]
fn the_default_limits_are_the_spec_numbers() {
    let want = Limits {
        total_bytes: 64 * 1024 * 1024,
        rels: 10_000,
        sheets_per_call: 50,
        slides_per_call: 200,
        max_rows: 1_048_576,
        max_cols: 16_384,
        row_cells: 16_384,
        doc_cells: 200_000,
        cells_looked_at: 2_000_000,
        cell_chars: 32_767,
        shared_strings: 1_000_000,
        shared_bytes: 8 * 1024 * 1024,
        styles_xf: 65_536,
        num_fmts: 1_000,
        comments: 1_000,
        authors: 10_000,
        output_chars: 100_000,
    };
    assert_eq!(Limits::DEFAULT, want);
    assert_eq!(MAX_TOTAL_BYTES, 64 * 1024 * 1024);
}
