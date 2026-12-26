//! The page list and the tags are bounded and checked before the work (plans/review-office-docs.md S4 and S7). Every input is written here
//! from documentation, not recorded.

use std::time::Instant;

use super::office::read_package;
use super::office_pkg::Limits;
use super::pdf::parse_pages;
use super::testzip::zip_of;
use super::xml_scan::{Event, Scanner, MAX_DEPTH};

#[test]
fn a_huge_page_range_or_a_long_page_list_is_refused_before_it_is_made() {
    let e = parse_pages("1-4000000000").unwrap_err();
    assert!(e.contains("too long a range"), "{e}");
    let start = Instant::now();
    let many = "1-9999,".repeat(100_000 / 7);
    let e = parse_pages(&many).unwrap_err();
    assert!(e.contains("more than 10000 pages named"), "{e}");
    let single = "1,".repeat(50_000);
    assert!(parse_pages(&single).unwrap_err().contains("more than 10000 pages named"));
    assert!(start.elapsed().as_millis() < 2_000, "{:?}", start.elapsed());
    // Up to the cap the list is still made (the callers' own limits then say 50 pages or 200 sheets).
    assert_eq!(parse_pages("1-9999,10000").unwrap().len(), 10_000);
}

fn events(xml: &str) -> Result<usize, String> {
    let mut n = 0;
    for e in Scanner::new(xml, MAX_DEPTH) {
        if let Event::End { .. } = e? {
            n += 1;
        }
    }
    Ok(n)
}

#[test]
fn an_end_tag_must_close_the_element_last_opened() {
    assert_eq!(events("<a><b/><c>x</c></a>"), Ok(2));
    assert_eq!(events("<a><b></a></b>").unwrap_err(), "the end tag a does not close b: refused (the XML is not well formed)");
    assert_eq!(events("<a></a></a>").unwrap_err(), "the end tag a closes nothing: refused (the XML is not well formed)");
    // The name in the sentence is made plain.
    assert!(events("<a></b\u{202E}>").unwrap_err().contains("bU+202E"));
    // `</x >` closes `x`; an element still open at the end is not an error (the readers stop where the text stops).
    assert_eq!(events("<x>t</x >"), Ok(1));
    assert_eq!(events("<x><y>t"), Ok(0));
    // A document whose tags do not nest is refused, as a viewer refuses it.
    let bad = zip_of(&[("word/document.xml", b"<w:document><w:body><w:p><w:r><w:t>x</w:p></w:t></w:r></w:body></w:document>".to_vec(), true)]);
    let e = read_package(&bad, &Limits::DEFAULT, None, |_| true).unwrap_err();
    assert!(e.contains("does not close"), "{e}");
}
