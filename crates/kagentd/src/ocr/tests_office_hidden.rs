//! Content a viewer hides is read and labelled, never shown bare, and a visibility value the reader does not know counts as hidden
//! (plans/review-office-docs.md S1). Every file is built here from documentation, not recorded; the attribute names marked in the spec as not
//! confirmed are from the schema as remembered.

use super::office::read_package;
use super::office_pkg::Limits;
use super::tests_pptx::{deck, para, slide};
use super::tests_xlsx::{book, ws};
use super::testzip::zip_of;

fn read(bytes: &[u8]) -> super::office::OfficeText {
    read_package(bytes, &Limits::DEFAULT, None, |_| true).unwrap().unwrap()
}

fn one_slide(shapes: &str) -> Vec<u8> {
    deck(&["rId1"], &[("rId1", "slide", "slides/slide1.xml")], &[("ppt/slides/slide1.xml", slide("", shapes))])
}

/// A shape whose `cNvPr` carries `attrs`.
fn shape_with(attrs: &str, text: &str) -> String {
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"x\" {attrs}/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>{}</p:txBody></p:sp>", para(text))
}

#[test]
fn a_hidden_shape_or_group_is_read_and_labelled_and_an_unknown_value_counts_as_hidden() {
    let shapes = format!(
        "{}{}{}<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"5\" name=\"g\" hidden=\"1\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{}</p:grpSp>{}",
        shape_with("", "shown"),
        shape_with("hidden=\"1\"", "secret"),
        shape_with("hidden=\"maybe\"", "unknown"),
        shape_with("", "in a hidden group"),
        shape_with("hidden=\"0\"", "after"),
    );
    assert_eq!(read(&one_slide(&shapes)).text, "## Slide 1 of 1\nshown\n(hidden shape) secret\n(hidden shape) unknown\n(hidden shape) in a hidden group\nafter");
}

fn alternate(requires: &str) -> String {
    format!("<mc:AlternateContent><mc:Choice Requires=\"{requires}\">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>", shape_with("", "choice"), shape_with("", "fallback"))
}

#[test]
fn an_alternate_block_reads_the_version_a_viewer_shows_and_says_so() {
    let doc = read(&one_slide(&alternate("p14")));
    assert_eq!(doc.text, "## Slide 1 of 1\nchoice");
    assert_eq!(doc.notes, ["(1 alternate block (mc:AlternateContent): the version a viewer shows was read, the other was not)"]);
    // A Choice that requires what no viewer knows is skipped by the viewer: the owner sees the Fallback.
    assert_eq!(read(&one_slide(&alternate("zz9"))).text, "## Slide 1 of 1\nfallback");
    assert_eq!(read(&one_slide(&alternate("p14 zz9"))).text, "## Slide 1 of 1\nfallback");
}

fn docx(body: &str) -> Vec<u8> {
    zip_of(&[("word/document.xml", format!("<w:document xmlns:w=\"x\"><w:body>{body}</w:body></w:document>").into_bytes(), true)])
}

#[test]
fn a_docx_vanished_run_is_labelled_and_its_alternate_block_reads_what_a_viewer_shows() {
    let body = "<w:p><w:r><w:t>seen </w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t><w:t> more</w:t></w:r><w:r><w:rPr><w:vanish w:val=\"0\"/></w:rPr><w:t> plain</w:t></w:r></w:p>";
    assert_eq!(read(&docx(body)).text, "seen [hidden text: secret more] plain");
    // A paragraph mark's own `w:vanish` (in `w:pPr`) hides no run.
    assert_eq!(read(&docx("<w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r><w:t>kept</w:t></w:r></w:p>")).text, "kept");
    let alt = |req: &str| format!("<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"{req}\"><w:t>choice</w:t></mc:Choice><mc:Fallback><w:t>fallback</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>");
    let doc = read(&docx(&alt("wps")));
    assert_eq!((doc.text.as_str(), doc.notes.len()), ("choice", 1));
    assert_eq!(read(&docx(&alt("zz9"))).text, "fallback");
}

fn sheet(before: &str, rows: &str, after: &str) -> Vec<u8> {
    let ns = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"";
    let xml = format!("<worksheet {ns}>{before}<sheetData>{rows}</sheetData>{after}</worksheet>");
    book(&["name=\"S\" sheetId=\"1\" r:id=\"rId1\""], &[("rId1", "worksheet", "worksheets/sheet1.xml")], &[("xl/worksheets/sheet1.xml", xml)])
}

fn c(at: &str, v: &str) -> String {
    format!("<c r=\"{at}\" t=\"str\"><v>{v}</v></c>")
}

#[test]
fn xlsx_hidden_columns_and_cells_under_a_merge_are_labelled() {
    let row = format!("<row r=\"1\">{}{}{}{}</row>", c("A1", "a"), c("B1", "b"), c("C1", "c"), c("D1", "d"));
    let doc = read(&sheet("<cols><col min=\"2\" max=\"3\" hidden=\"1\"/></cols>", &row, ""));
    assert_eq!(doc.text, "## Sheet 1 of 1: \"S\"\n1: a | (hidden column) b | (hidden column) c | d");
    let doc = read(&sheet("", &row, "<mergeCells count=\"1\"><mergeCell ref=\"A1:C1\"/></mergeCells>"));
    assert_eq!(doc.text, "## Sheet 1 of 1: \"S\"\n1: a | (under a merge) b | (under a merge) c | d");
}

#[test]
fn xlsx_zero_height_rows_and_the_empty_format_are_labelled_hidden() {
    let rows = format!("<row r=\"1\" ht=\"0\" customHeight=\"1\">{}</row><row r=\"2\" ht=\"15\">{}</row><row r=\"3\" hidden=\"maybe\">{}</row>", c("A1", "x"), c("A2", "y"), c("A3", "z"));
    assert_eq!(read(&sheet("", &rows, "")).text, "## Sheet 1 of 1: \"S\"\n1 (hidden): x\n2: y\n3 (hidden): z");
    // A sheet whose rows are zero height unless they say otherwise.
    let rows = format!("<row r=\"1\">{}</row><row r=\"2\" ht=\"15\" customHeight=\"1\">{}</row>", c("A1", "x"), c("A2", "y"));
    assert_eq!(read(&sheet("<sheetFormatPr defaultRowHeight=\"15\" zeroHeight=\"1\"/>", &rows, "")).text, "## Sheet 1 of 1: \"S\"\n1 (hidden): x\n2: y");
    let styles = "<styleSheet><numFmts count=\"1\"><numFmt numFmtId=\"164\" formatCode=\";;;\"/></numFmts><cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"164\"/></cellXfs></styleSheet>";
    let ns = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"";
    let x = book(
        &["name=\"S\" sheetId=\"1\" r:id=\"rId1\""],
        &[("rId1", "worksheet", "worksheets/sheet1.xml")],
        &[("xl/worksheets/sheet1.xml", format!("<worksheet {ns}><sheetData><row r=\"1\"><c r=\"A1\" s=\"1\"><v>42</v></c><c r=\"B1\" s=\"1\" t=\"str\"><v>words</v></c><c r=\"C1\" s=\"0\"><v>7</v></c></row></sheetData></worksheet>")), ("xl/styles.xml", styles.into())],
    );
    assert_eq!(read(&x).text, "## Sheet 1 of 1: \"S\"\n1: (hidden by its number format) 42 | (hidden by its number format) words | 7");
}

#[test]
fn an_unknown_sheet_state_counts_as_hidden() {
    let x = book(&["name=\"S\" sheetId=\"1\" state=\"sideways\" r:id=\"rId1\""], &[("rId1", "worksheet", "worksheets/sheet1.xml")], &[("xl/worksheets/sheet1.xml", ws(&format!("<row r=\"1\">{}</row>", c("A1", "x"))))]);
    let doc = read(&x);
    assert_eq!(doc.what, "workbook, 1 sheet (1 hidden)");
    assert_eq!(doc.text, "## Sheet 1 of 1: \"S\" (hidden?)\n1: x");
}

fn ods(tables: &str) -> Vec<u8> {
    super::tests_ods::ods(tables, "")
}

fn cell(text: &str, extra: &str) -> String {
    format!("<table:table-cell {extra} office:value-type=\"string\"><text:p>{text}</text:p></table:table-cell>")
}

#[test]
fn ods_hidden_columns_label_their_cells_even_inside_a_repeated_run() {
    let cols = "<table:table-column table:number-columns-repeated=\"1\"/><table:table-column table:visibility=\"collapse\"/><table:table-column table:number-columns-repeated=\"2\"/>";
    let row = format!("<table:table-row>{}{}</table:table-row>", cell("x", "table:number-columns-repeated=\"3\""), cell("d", ""));
    let doc = read(&ods(&format!("<table:table table:name=\"S\">{cols}{row}</table:table>")));
    assert_eq!(doc.text, "## Sheet 1 of 1: \"S\"\n1: x | (hidden column) x | x | d");
}

#[test]
fn unknown_visibility_values_of_ods_odp_and_pptx_count_as_hidden() {
    let t = |attrs: &str, row: &str| format!("<table:table table:name=\"S\" {attrs}><table:table-row {row}>{}</table:table-row></table:table>", cell("x", ""));
    assert_eq!(read(&ods(&t("table:display=\"maybe\"", ""))).text, "## Sheet 1 of 1: \"S\" (hidden)\n1: x");
    assert_eq!(read(&ods(&t("", "table:visibility=\"weird\""))).text, "## Sheet 1 of 1: \"S\"\n1 (hidden): x");
    let page = "<draw:page draw:name=\"p\" presentation:visibility=\"weird\"><draw:frame><draw:text-box><text:p>w</text:p></draw:text-box></draw:frame></draw:page>";
    assert_eq!(read(&super::tests_odp::odp(page, "")).text, "## Slide 1 of 1 (hidden)\nw");
    let d = deck(&["rId1"], &[("rId1", "slide", "slides/slide1.xml")], &[("ppt/slides/slide1.xml", slide("show=\"2\"", &shape_with("", "s")))]);
    assert_eq!(read(&d).text, "## Slide 1 of 1 (hidden)\ns");
}
