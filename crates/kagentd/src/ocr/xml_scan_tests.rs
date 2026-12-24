//! The scanner (office-documents.md section 8): order, refusals, depth, attributes, decoding.

use super::{local_name, Event, Scanner, MAX_DEPTH};

/// The events of `xml` as short strings: `<name>`, `<name/>`, `</name>`, `"text"`.
fn events(xml: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for e in Scanner::new(xml, MAX_DEPTH) {
        out.push(match e? {
            Event::Start { name, empty: true, .. } => format!("<{name}/>"),
            Event::Start { name, .. } => format!("<{name}>"),
            Event::End { name } => format!("</{name}>"),
            Event::Text(t) => {
                let mut s = String::new();
                t.push_to(&mut s);
                format!("\"{s}\"")
            }
        });
    }
    Ok(out)
}

fn first_attrs(xml: &str) -> super::Attrs<'_> {
    match Scanner::new(xml, MAX_DEPTH).next().unwrap().unwrap() {
        Event::Start { attrs, .. } => attrs,
        other => panic!("not a start tag: {other:?}"),
    }
}

#[test]
fn events_come_in_document_order_with_decoded_text() {
    let xml = "<?xml version=\"1.0\"?><!-- a comment <b> --><a x=\"1>2\">one &amp; <![CDATA[<two>]]><b/>three</a>tail";
    assert_eq!(events(xml).unwrap(), ["<a>", "\"one & \"", "\"<two>\"", "<b/>", "\"three\"", "</a>", "\"tail\""]);
}

#[test]
fn a_doctype_or_entity_anywhere_refuses() {
    for xml in [
        "<!DOCTYPE d [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><a>&xxe;</a>",
        "<a>text</a><!doctype late>",
        "<a><!ENTITY e \"x\"></a>",
        "<a><!DocType mixed></a>",
        "<a><!entity lower></a>",
    ] {
        let err = events(xml).unwrap_err();
        assert!(err.contains("DTD or an entity"), "{xml}: {err}");
    }
    // After the error nothing more comes.
    let mut s = Scanner::new("<!DOCTYPE x><a/>", MAX_DEPTH);
    assert!(s.next().unwrap().is_err());
    assert!(s.next().is_none());
}

#[test]
fn depth_101_refuses_and_100_reads() {
    let ok = format!("{}{}", "<a>".repeat(MAX_DEPTH), "</a>".repeat(MAX_DEPTH));
    assert!(events(&ok).is_ok());
    let deep = format!("{}{}", "<a>".repeat(MAX_DEPTH + 1), "</a>".repeat(MAX_DEPTH + 1));
    assert!(events(&deep).unwrap_err().contains("deeper than 100"));
    // Empty elements do not nest, and closing goes back up.
    let flat = "<a/>".repeat(10_000) + &"<a></a>".repeat(10_000);
    assert!(events(&flat).is_ok());
    // A hostile run of end tags closes nothing: refused (it used to be read; end tags are checked now).
    assert!(events(&"</a>".repeat(50)).unwrap_err().contains("closes nothing"));
}

#[test]
fn attributes_take_both_quotes_and_whole_names() {
    let a = first_attrs("<s sheetId=\"1\" r:id=\"rId9\" name='a \"b\"'/>");
    assert_eq!(a.get("name").as_deref(), Some("a \"b\""));
    assert_eq!(a.get("sheetId").as_deref(), Some("1"));
    assert_eq!(a.get("id"), None, "a whole name is compared");
    assert_eq!(a.get("r:id").as_deref(), Some("rId9"));
    assert_eq!(a.rel_id().as_deref(), Some("rId9"), "the prefixed id, never sheetId");
    // A bare id is not a relationship id (p:sldId has both).
    let sld = first_attrs("<p:sldId id=\"256\" r:id=\"rId2\"/>");
    assert_eq!((sld.get("id").as_deref(), sld.rel_id().as_deref()), (Some("256"), Some("rId2")));
    assert_eq!(first_attrs("<p:sldId id=\"256\"/>").rel_id(), None);
    // Spaces around `=`, and a malformed rest stops the list without a panic.
    let odd = first_attrs("<x a = 'one' b=\"two\" broken c=\"3\"/>");
    assert_eq!((odd.get("a").as_deref(), odd.get("b").as_deref(), odd.get("c")), (Some("one"), Some("two"), None));
    let bare = first_attrs("<x a=bare b=\"2\"/>");
    assert_eq!((bare.get("a"), bare.get("b")), (None, None));
    // A quote never closed leaves the tag unclosed: an error, never a panic.
    assert!(Scanner::new("<x a=\"never closed>", MAX_DEPTH).next().unwrap().is_err());
}

#[test]
fn an_attribute_value_is_decoded() {
    let a = first_attrs("<x v=\"a &amp; b &lt;c&gt; &lol; &#65;\"/>");
    assert_eq!(a.get("v").as_deref(), Some("a & b <c> &lol; A"));
}

#[test]
fn a_bom_before_the_root_is_ignored() {
    assert_eq!(events("\u{feff}<a>x</a>").unwrap(), ["<a>", "\"x\"", "</a>"]);
}

#[test]
fn local_name_drops_any_prefix() {
    assert_eq!((local_name("x:sheet"), local_name("sheet"), local_name("a:b:c"), local_name("")), ("sheet", "sheet", "c", ""));
}

#[test]
fn a_capped_push_never_splits_a_character_and_says_it_cut() {
    let xml = "<a>\u{10d}\u{10d}\u{10d}</a>";
    let mut s = Scanner::new(xml, MAX_DEPTH);
    s.next();
    let Some(Ok(Event::Text(t))) = s.next() else { panic!() };
    let mut out = String::new();
    assert!(t.push_capped(&mut out, 3));
    assert_eq!(out, "\u{10d}");
    let mut whole = String::new();
    assert!(!t.push_capped(&mut whole, 100));
    assert_eq!(whole, "\u{10d}\u{10d}\u{10d}");
}
