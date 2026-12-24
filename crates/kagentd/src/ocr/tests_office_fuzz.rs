//! A small deterministic fuzz of every office reader (office-documents.md section 7): a fixed seed, mutated bytes of each valid fixture (the
//! zip as a whole, and the XML of its parts zipped again stored), a bounded number of rounds. Whatever comes back, nothing panics and the
//! time stays bounded.

use kagent_core::safety::hidden_char;

use std::time::Instant;

use super::office::read_package;
use super::office_pkg::Limits;
use super::testzip::zip_of;

const DOCX: &[u8] = include_bytes!("fixtures/sample.docx");
const ODT: &[u8] = include_bytes!("fixtures/sample.odt");
const ROUNDS: usize = 300;

/// xorshift64: the same numbers on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The parts of the fixtures as XML text: a workbook, a spreadsheet, a text document.
fn xml_fixtures() -> Vec<Vec<(&'static str, String)>> {
    let t = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
    let xlsx = vec![
        ("xl/workbook.xml", "<workbook xmlns:r=\"r\"><workbookPr date1904=\"0\"/><sheets><sheet name=\"A\" r:id=\"rId1\" state=\"hidden\"/><sheet name=\"B\" r:id=\"rId2\"/></sheets></workbook>".to_string()),
        ("xl/_rels/workbook.xml.rels", format!("<Relationships><Relationship Id=\"rId1\" Type=\"{t}worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{t}worksheet\" Target=\"/xl/worksheets/sheet2.xml\"/><Relationship Id=\"rId3\" Type=\"{t}sharedStrings\" Target=\"sharedStrings.xml\"/><Relationship Id=\"rId4\" Type=\"{t}styles\" Target=\"styles.xml\"/></Relationships>")),
        ("xl/sharedStrings.xml", "<sst count=\"2\"><si><t>one</t></si><si><r><t>two</t></r><rPh><t>x</t></rPh></si></sst>".to_string()),
        ("xl/styles.xml", "<styleSheet><numFmts><numFmt numFmtId=\"164\" formatCode=\"yyyy-mm-dd\"/></numFmts><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"164\"/><xf numFmtId=\"22\"/></cellXfs></styleSheet>".to_string()),
        ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"1\" hidden=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" s=\"1\"><v>46379</v></c><c r=\"D1\"><f>A1</f><v>3</v></c></row><row r=\"9\"><c r=\"XFD9\" t=\"inlineStr\"><is><t>far</t></is></c></row></sheetData></worksheet>".to_string()),
        ("xl/worksheets/_rels/sheet1.xml.rels", format!("<Relationships><Relationship Id=\"c\" Type=\"{t}comments\" Target=\"../comments1.xml\"/><Relationship Id=\"h\" Type=\"{t}hyperlink\" Target=\"http://x.invalid\" TargetMode=\"External\"/></Relationships>")),
        ("xl/comments1.xml", "<comments><authors><author>Ana</author></authors><commentList><comment ref=\"A1\" authorId=\"0\"><text><t>note</t></text></comment></commentList></comments>".to_string()),
        ("xl/worksheets/sheet2.xml", "<worksheet><sheetData><row><c t=\"b\"><v>1</v></c><c t=\"e\"><v>#N/A</v></c><c s=\"2\"><v>46379.5</v></c></row></sheetData></worksheet>".to_string()),
    ];
    let ods = vec![
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet".to_string()),
        ("META-INF/manifest.xml", "<manifest:manifest><manifest:file-entry manifest:full-path=\"content.xml\"/></manifest:manifest>".to_string()),
        ("content.xml", "<office:document-content><office:automatic-styles><style:style style:name=\"t\" style:family=\"table\"><style:table-properties table:display=\"false\"/></style:style></office:automatic-styles><office:body><office:spreadsheet>\
            <table:table table:name=\"A\" table:style-name=\"t\"><table:table-row table:number-rows-repeated=\"3\"><table:table-cell table:number-columns-repeated=\"2\"><text:p>a<text:s text:c=\"3\"/>b</text:p></table:table-cell><table:covered-table-cell/>\
            <table:table-cell office:value-type=\"float\" office:value=\"1\"><office:annotation><dc:creator>Bo</dc:creator><text:p>c</text:p></office:annotation></table:table-cell></table:table-row>\
            <table:table-row table:number-rows-repeated=\"1048576\"><table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row></table:table>\
            <table:table table:name=\"B\"><table:table-row><table:table-cell><table:table><table:table-row><table:table-cell><text:p>in</text:p></table:table-cell></table:table-row></table:table></table:table-cell></table:table-row></table:table>\
            </office:spreadsheet></office:body></office:document-content>".to_string()),
    ];
    let docx = vec![("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>a &amp; b</w:t><w:tab/><w:br/></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>".to_string())];
    // From documentation, not recorded: a deck and an odp.
    let ns = "xmlns:p=\"p\" xmlns:a=\"a\" xmlns:r=\"r\" xmlns:mc=\"mc\"";
    let pptx = vec![
        ("ppt/presentation.xml", format!("<p:presentation {ns}><p:sldIdLst><p:sldId id=\"256\" r:id=\"rId1\"/><p:sldId id=\"257\" r:id=\"rId2\"/></p:sldIdLst></p:presentation>")),
        ("ppt/_rels/presentation.xml.rels", format!("<Relationships><Relationship Id=\"rId1\" Type=\"{t}slide\" Target=\"slides/slide1.xml\"/><Relationship Id=\"rId2\" Type=\"{t}slide\" Target=\"/ppt/slides/slide2.xml\"/><Relationship Id=\"rId3\" Type=\"{t}commentAuthors\" Target=\"commentAuthors.xml\"/></Relationships>")),
        ("ppt/slides/slide1.xml", format!("<p:sld {ns} show=\"0\"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>t &amp; u</a:t></a:r><a:br/><a:fld><a:t>f</a:t></a:fld></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:nvPr><p:ph type=\"sldNum\"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>1</a:t></a:r></a:p></p:txBody></p:sp><p:graphicFrame><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>c</a:t></a:r></a:p></a:txBody></a:tc><a:tc hMerge=\"1\"/></a:tr></a:tbl></p:graphicFrame></p:spTree></p:cSld></p:sld>")),
        ("ppt/slides/_rels/slide1.xml.rels", format!("<Relationships><Relationship Id=\"n\" Type=\"{t}notesSlide\" Target=\"../notesSlides/notesSlide1.xml\"/><Relationship Id=\"c\" Type=\"{t}comments\" Target=\"../comments/comment1.xml\"/><Relationship Id=\"h\" Type=\"{t}hyperlink\" Target=\"http://x.invalid\" TargetMode=\"External\"/></Relationships>")),
        ("ppt/notesSlides/notesSlide1.xml", format!("<p:notes {ns}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type=\"body\"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>say</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>")),
        ("ppt/comments/comment1.xml", "<p:cmLst><p:cm authorId=\"0\"><p:text>note</p:text></p:cm></p:cmLst>".to_string()),
        ("ppt/commentAuthors.xml", "<p:cmAuthorLst><p:cmAuthor id=\"0\" name=\"Ana\"/></p:cmAuthorLst>".to_string()),
        ("ppt/slides/slide2.xml", format!("<p:sld {ns}><mc:AlternateContent><mc:Choice><p:sp><p:txBody><a:p><a:r><a:t>in</a:t></a:r></a:p></p:txBody></p:sp></mc:Choice><mc:Fallback><a:t>out</a:t></mc:Fallback></mc:AlternateContent></p:sld>")),
    ];
    let odp = vec![
        ("mimetype", "application/vnd.oasis.opendocument.presentation".to_string()),
        ("META-INF/manifest.xml", "<manifest:manifest><manifest:file-entry manifest:full-path=\"content.xml\"/></manifest:manifest>".to_string()),
        ("content.xml", "<office:document-content><office:automatic-styles><style:style style:name=\"dp\" style:family=\"drawing-page\"><style:drawing-page-properties presentation:visibility=\"hidden\"/></style:style></office:automatic-styles><office:body><office:presentation>\
            <draw:page draw:name=\"a\" draw:style-name=\"dp\"><draw:frame><svg:title>x</svg:title><draw:text-box><text:p>a<text:s text:c=\"3\"/>b</text:p></draw:text-box></draw:frame><draw:frame><table:table><table:table-row table:number-rows-repeated=\"99999999999\"><table:table-cell table:number-columns-repeated=\"99999999999\"><text:p>z</text:p></table:table-cell><table:covered-table-cell/></table:table-row></table:table></draw:frame>\
            <office:annotation><dc:creator>Bo</dc:creator><text:p>c</text:p></office:annotation><presentation:notes><draw:frame><draw:text-box><text:p>n</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>\
            <draw:page draw:name=\"b\"/></office:presentation></office:body></office:document-content>".to_string()),
    ];
    vec![xlsx, ods, docx, pptx, odp]
}

/// Bytes that make XML interesting: tag and quote characters, entity starts, digits for huge counts.
const NOISE: &[u8] = b"<>/=\"'&;#:!?[]- \n0123456789x";

/// Characters that hide or turn text: controls, direction overrides and isolates, zero-width ones, line and paragraph separators, a tag letter.
const HIDDEN: &[char] = &['\u{1}', '\u{7}', '\u{1b}', '\u{202E}', '\u{2066}', '\u{200B}', '\u{200F}', '\u{2028}', '\u{2029}', '\u{FEFF}', '\u{E0041}', '\u{E007F}'];

/// One file read twice (the default limits, and small ones with pages): each call is bounded in output, notes, time, and never lets a hidden
/// character through.
fn check(bytes: &[u8], small: &Limits) {
    for (limits, pages) in [(&Limits::DEFAULT, None), (small, Some(&[1u32, 2, 3][..]))] {
        let started = Instant::now();
        if let Ok(Some(doc)) = read_package(bytes, limits, pages, |_| true) {
            assert!(doc.text.chars().count() <= limits.output_chars, "{} characters", doc.text.chars().count());
            assert!(doc.notes.len() <= 24, "{:?}", doc.notes);
            assert!(doc.text.chars().all(|c| !hidden_char(c) || c == '\n' || c == '\t'), "a hidden character reached the text: {:?}", doc.text);
        }
        assert!(started.elapsed().as_secs_f64() < 2.0, "one call took {:?}", started.elapsed());
    }
}

#[test]
fn mutated_documents_never_panic_and_take_bounded_time() {
    let started = Instant::now();
    let mut rng = Rng(0x5eed_0ff1_ce00_2026);
    let small = Limits { doc_cells: 50, output_chars: 2_000, cell_chars: 20, total_bytes: 64 * 1024, ..Limits::DEFAULT };
    let fixtures = xml_fixtures();
    let mut zips: Vec<Vec<u8>> = vec![DOCX.to_vec(), ODT.to_vec()];
    zips.extend(fixtures.iter().map(|parts| zip_of(&parts.iter().map(|(n, x)| (*n, x.as_bytes().to_vec(), true)).collect::<Vec<_>>())));
    // The fixtures themselves read.
    for z in &zips {
        assert!(read_package(z, &Limits::DEFAULT, None, |_| true).unwrap().is_some());
    }
    // The zip as a whole: any byte anywhere (the directory, the headers, the deflate streams).
    for z in &zips {
        for _ in 0..ROUNDS {
            let mut m = z.clone();
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(m.len());
                m[at] = rng.next() as u8;
            }
            check(&m, &small);
        }
    }
    // The XML of each part, zipped again stored, so the parsers see the damage.
    for parts in &fixtures {
        for _ in 0..ROUNDS {
            let mut changed: Vec<(&str, Vec<u8>, bool)> = parts.iter().map(|(n, x)| (*n, x.as_bytes().to_vec(), false)).collect();
            for _ in 0..1 + rng.below(6) {
                let p = rng.below(changed.len());
                let data = &mut changed[p].1;
                if data.is_empty() {
                    continue;
                }
                let at = rng.below(data.len());
                match rng.below(5) {
                    // Only ASCII bytes are replaced, so the part stays UTF-8 and reaches the parser.
                    0 | 1 if data[at].is_ascii() => data[at] = NOISE[rng.below(NOISE.len())],
                    2 => {
                        let at = (0..=at).rev().find(|i| data.get(*i).is_some_and(u8::is_ascii)).unwrap_or(0);
                        data.splice(at..at, b"99999999999999999999".iter().copied());
                    }
                    // A run of hidden characters, put before an ASCII byte so the part stays UTF-8.
                    3 => {
                        let at = (0..=at).rev().find(|i| data.get(*i).is_some_and(u8::is_ascii)).unwrap_or(0);
                        let run: String = (0..1 + rng.below(50)).map(|_| HIDDEN[rng.below(HIDDEN.len())]).collect();
                        data.splice(at..at, run.into_bytes());
                    }
                    _ => {
                        let end = (at + rng.below(40)).min(data.len());
                        if data[at..end].iter().all(u8::is_ascii) {
                            data.drain(at..end);
                        }
                    }
                }
            }
            check(&zip_of(&changed), &small);
        }
    }
    assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
}
