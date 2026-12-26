//! The bounds of the review (plans/review-office-docs.md M1 to M3): a hostile file small on disk never makes a reader hold more than the answer
//! could show, a cell the grid refuses costs nothing and counts against the work budget, and a repeated empty row ends at once. Every file is
//! built here from documentation, not recorded (SpreadsheetML shared strings and cells, ODF 1.3 Part 3 9.1.3 to 9.1.5).

use super::office_grid::max_held;
use super::office_lines::PUSHES;
use super::office_pkg::Limits;
use super::testzip::zip_of;
use super::tests_xlsx::ws;

// The parts are stored, not deflated: a part this repetitive would be refused by the ratio check before the bound under test is reached.

/// A one-sheet workbook with one shared string `s` and the rows `rows`.
fn with_shared(s: &str, rows: &str) -> Vec<u8> {
    let ns = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let t = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
    let rels = format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{t}worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{t}sharedStrings\" Target=\"sharedStrings.xml\"/></Relationships>");
    zip_of(&[
        ("xl/workbook.xml", format!("<workbook {ns}><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>").into_bytes(), false),
        ("xl/_rels/workbook.xml.rels", rels.into_bytes(), false),
        ("xl/worksheets/sheet1.xml", ws(rows).into_bytes(), false),
        ("xl/sharedStrings.xml", format!("<sst><si><t>{s}</t></si></sst>").into_bytes(), false),
    ])
}

/// An ODF file of `mime` whose body is `body` (`office:spreadsheet` or `office:presentation`).
fn odf(mime: &str, kind: &str, body: &str) -> Vec<u8> {
    let content = format!("<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"><office:body><office:{kind}>{body}</office:{kind}></office:body></office:document-content>");
    zip_of(&[("mimetype", mime.as_bytes().to_vec(), false), ("content.xml", content.into_bytes(), false)])
}

fn ods(body: &str) -> Vec<u8> {
    odf("application/vnd.oasis.opendocument.spreadsheet", "spreadsheet", body)
}

fn odp(body: &str) -> Vec<u8> {
    odf("application/vnd.oasis.opendocument.presentation", "presentation", body)
}

/// One long string of four-byte characters: 32,767 of them, the most a cell holds.
fn long_text() -> String {
    "\u{1F600}".repeat(Limits::DEFAULT.cell_chars)
}

fn assert_bounded(text: &str, notes: &[String]) {
    let l = Limits::DEFAULT;
    assert!(text.chars().count() <= l.output_chars, "{} characters", text.chars().count());
    assert!(notes.iter().any(|n| n.contains("cut at 100000 characters")), "{notes:?}");
    // The grid never held more than the answer plus one cell (and the few characters of a row's number and separators).
    assert!(max_held() <= l.output_chars + l.cell_chars + 64, "held {}", max_held());
}

#[test]
fn one_long_shared_string_named_by_a_whole_row_is_cut_at_the_answer_not_held_16384_times() {
    let cells: String = (1..=16_384u64).map(|c| format!("<c r=\"{}1\" t=\"s\"><v>0</v></c>", super::office_grid::col_name(c))).collect();
    let doc = super::tests_xlsx::read_with(&with_shared(&long_text(), &format!("<row r=\"1\">{cells}</row>")), &Limits::DEFAULT, None);
    assert_bounded(&doc.text, &doc.notes);
    assert!(doc.text.starts_with("## Sheet 1 of 1: \"S\"\n1: \u{1F600}"));
}

#[test]
fn one_long_ods_cell_repeated_over_every_column_is_cut_at_the_answer() {
    let row = format!("<table:table-row><table:table-cell table:number-columns-repeated=\"16384\" office:value-type=\"string\"><text:p>{}</text:p></table:table-cell></table:table-row>", long_text());
    let doc = super::tests_ods::read_with(&ods(&format!("<table:table table:name=\"S\">{row}</table:table>")), &Limits::DEFAULT, None);
    assert_bounded(&doc.text, &doc.notes);
}

#[test]
fn one_long_odp_table_cell_repeated_over_every_column_is_cut_at_the_answer() {
    let row = format!("<table:table-row><table:table-cell table:number-columns-repeated=\"16384\"><text:p>{}</text:p></table:table-cell></table:table-row>", long_text());
    let page = format!("<draw:page draw:name=\"p\"><draw:frame><table:table>{row}</table:table></draw:frame></draw:page>");
    let doc = super::tests_odp::read_with(&odp(&page), &Limits::DEFAULT, None);
    // A slide line is at most one cell long: the row holds a few copies, is cut with [...], and the copies left out are counted.
    assert!(doc.text.chars().count() <= Limits::DEFAULT.cell_chars + 40, "{}", doc.text.chars().count());
    assert!(doc.text.ends_with("[...]"));
    let over = doc.notes.iter().find(|n| n.contains("repeated table cells past")).unwrap_or_else(|| panic!("{:?}", doc.notes));
    assert!(over.starts_with("(1638"), "{over}");
}

/// About 1.2M copies (within the 32 MB of a part) of an out-of-order cell, each naming the one long shared string.
fn out_of_order(copies: usize) -> Vec<u8> {
    let cells = "<c r=\"B1\" t=\"s\"><v>0</v></c>".to_string() + &"<c r=\"A1\" t=\"s\"><v>0</v></c>".repeat(copies);
    with_shared(&"x".repeat(32_767), &format!("<row r=\"1\">{cells}</row>"))
}

#[test]
fn a_refused_cell_costs_nothing_and_counts_against_the_work_budget() {
    // Within the default budget every copy is looked at, refused as out of order and counted; the row prints its one cell.
    let doc = super::tests_xlsx::read_with(&out_of_order(1_150_000), &Limits::DEFAULT, None);
    assert!(doc.notes.iter().any(|n| n == "(1150000 cells out of order in their row: not printed)"), "{:?}", doc.notes);
    assert!(doc.text.starts_with("## Sheet 1 of 1: \"S\"\n1 (from B): xxx"));
    // With a small work budget the grid stops at it and says so.
    let small = Limits { cells_looked_at: 1_000, ..Limits::DEFAULT };
    let doc = super::tests_xlsx::read_with(&out_of_order(1_150_000), &small, None);
    let cut = doc.notes.iter().find(|n| n.starts_with("(cut at 1000 cells looked at")).unwrap_or_else(|| panic!("{:?}", doc.notes));
    assert!(cut.contains("the document holds more cells than are read in one call"), "{cut}");
    assert!(doc.notes.iter().any(|n| n == "(999 cells out of order in their row: not printed)"), "{:?}", doc.notes);
}

#[test]
fn an_odp_row_of_control_characters_repeated_a_hundred_billion_times_ends_in_one_step() {
    let cell = format!("<table:table-cell><text:p>{}</text:p></table:table-cell>", "\u{1}".repeat(131_072));
    let row = format!("<table:table-row table:number-rows-repeated=\"99999999999\">{cell}</table:table-row>");
    let page = format!("<draw:page draw:name=\"p\"><draw:frame><table:table>{row}</table:table></draw:frame></draw:page>");
    PUSHES.with(|p| p.set(0));
    let doc = super::tests_odp::read_with(&odp(&page), &Limits::DEFAULT, None);
    assert_eq!(doc.text, "## Slide 1 of 1\n(no text on this slide)");
    // The row's line is cleaned once and found empty: `push` is never called for it.
    assert_eq!(PUSHES.with(std::cell::Cell::get), 0);
}

/// Small limits, the same shapes: the bound is proved without a test that, broken, would hold gigabytes.
const SMALL: Limits = Limits { output_chars: 2_000, cell_chars: 500, ..Limits::DEFAULT };

fn assert_small(text: &str, notes: &[String]) {
    assert!(text.chars().count() <= SMALL.output_chars, "{} characters", text.chars().count());
    assert!(notes.iter().any(|n| n.contains("cut at 2000 characters")), "{notes:?}");
    assert!(max_held() <= SMALL.output_chars + SMALL.cell_chars + 64, "held {}", max_held());
}

#[test]
fn small_limits_one_shared_string_in_every_column_holds_at_most_the_answer_and_one_cell() {
    let cells: String = (1..=16_384u64).map(|c| format!("<c r=\"{}1\" t=\"s\"><v>0</v></c>", super::office_grid::col_name(c))).collect();
    let doc = super::tests_xlsx::read_with(&with_shared(&"y".repeat(500), &format!("<row r=\"1\">{cells}</row>")), &SMALL, None);
    assert_small(&doc.text, &doc.notes);
}

#[test]
fn small_limits_one_repeated_ods_cell_holds_at_most_the_answer_and_one_cell() {
    let row = format!("<table:table-row><table:table-cell table:number-columns-repeated=\"16384\" office:value-type=\"string\"><text:p>{}</text:p></table:table-cell></table:table-row>", "y".repeat(500));
    let doc = super::tests_ods::read_with(&ods(&format!("<table:table table:name=\"S\">{row}</table:table>")), &SMALL, None);
    assert_small(&doc.text, &doc.notes);
}

#[test]
fn an_odp_row_is_bounded_by_the_room_left_in_the_row_not_per_cell() {
    let cell = format!("<table:table-cell table:number-columns-repeated=\"16384\"><text:p>{}</text:p></table:table-cell>", long_text());
    let page = format!("<draw:page draw:name=\"p\"><draw:frame><table:table><table:table-row>{}</table:table-row></table:table></draw:frame></draw:page>", cell.repeat(50));
    let doc = super::tests_odp::read_with(&odp(&page), &Limits::DEFAULT, None);
    // The first cell fills the row (4 copies cross 100,000 characters); every later copy is only counted.
    assert!(doc.notes.iter().any(|n| n.starts_with("(819196 repeated table cells past")), "{:?}", doc.notes);
}

#[test]
fn a_line_of_only_control_characters_is_no_progress() {
    let mut lines = super::office_lines::Lines::new(100, 50);
    assert!(!lines.push("\u{1}\u{2}\u{7f}"), "an empty line must not count as kept");
    assert!(lines.items.is_empty());
    assert!(lines.push("a"));
}

#[test]
fn an_odp_cell_of_control_characters_repeated_is_empty_by_the_ods_rule() {
    let row = "<table:table-row><table:table-cell table:number-columns-repeated=\"5\"><text:p>\u{1}</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row>";
    let page = format!("<draw:page draw:name=\"p\"><draw:frame><table:table>{row}</table:table></draw:frame></draw:page>");
    assert_eq!(super::tests_odp::read_with(&odp(&page), &Limits::DEFAULT, None).text, "## Slide 1 of 1\nb");
}

#[test]
fn fifty_sheets_of_a_million_empty_repeated_rows_take_no_time() {
    // The ods `cells == 0` return is a speed shortcut: an empty repeated row costs nothing, whatever its counts.
    let row = "<table:table-row table:number-rows-repeated=\"1048576\"><table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row>";
    let tables: String = (1..=50).map(|i| format!("<table:table table:name=\"S{i}\">{row}</table:table>")).collect();
    let started = std::time::Instant::now();
    let doc = super::tests_ods::read_with(&ods(&tables), &Limits::DEFAULT, None);
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    assert_eq!(doc.text.matches("(no cells with text)").count(), 50);
}
