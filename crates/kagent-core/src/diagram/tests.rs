//! Tests of diagrams.md sections 1, 2 and 8: every limit at its edge and every refusal's text.

use super::*;
use serde_json::json;

fn seq(extra: Value) -> Value {
    let mut v = json!({"title": "Login", "type": "sequence", "evidence": "illustrative",
        "actors": [{"id": "api", "label": "API"}, {"id": "database", "label": "DB"}, {"id": "cache", "label": "Cache", "sub": "redis"}],
        "messages": [{"from": "api", "to": "database", "label": "query"}, {"from": "database", "to": "api", "label": "rows", "kind": "return"}]});
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    v
}

fn falls(spans: Value) -> Value {
    json!({"title": "Request", "type": "waterfall", "evidence": "measured", "unit": "ms", "spans": spans})
}

fn ok(v: &Value) -> Diagram {
    check(v).unwrap_or_else(|e| panic!("{e}"))
}

fn refused(v: &Value) -> String {
    check(v).expect_err("must be refused")
}

/// The refusal names exactly these problem lines.
fn lines(v: &Value) -> Vec<String> {
    refused(v).lines().filter(|l| l.starts_with("- ")).map(|l| l[2..].to_string()).collect()
}

fn text_of(n: usize) -> String {
    "x".repeat(n)
}

#[test]
fn a_sequence_is_checked_and_stored_with_its_defaults() {
    let d = ok(&seq(json!({})));
    let back = serde_json::to_value(&d).unwrap();
    assert_eq!(back["version"], 1);
    assert_eq!(back["type"], "sequence");
    assert_eq!(back["evidence"], "illustrative");
    assert_eq!(back["messages"][0]["kind"], "call", "the default is filled in");
    assert_eq!(back["messages"][1]["kind"], "return");
    assert!(back["actors"][0].get("sub").is_none());
    assert_eq!(back["actors"][2]["sub"], "redis");
}

#[test]
fn a_waterfall_is_checked_and_stored_with_its_defaults() {
    let d = ok(&falls(json!([{"id": "a", "name": "all", "start": 0, "end": 10.5}, {"id": "b", "name": "open", "start": 2, "status": "running", "parent": "a", "end": null}])));
    let back = serde_json::to_value(&d).unwrap();
    assert_eq!(back["spans"][0]["status"], "ok");
    assert_eq!(back["spans"][0]["end"], 10.5);
    assert!(back["spans"][1].get("end").is_none());
    assert_eq!(back["unit"], "ms");
    // A child outside its parent's time is drawn as it is.
    ok(&falls(json!([{"id": "a", "name": "p", "start": 5, "end": 6}, {"id": "b", "name": "c", "start": 0, "end": 9, "parent": "a"}])));
    for unit in ["us", "s"] {
        let mut v = falls(json!([{"id": "a", "name": "p", "start": 0, "end": 1}]));
        v["unit"] = json!(unit);
        ok(&v);
    }
}

/// The two-problem example of diagrams.md section 2, word for word in its form.
#[test]
fn all_problems_are_named_at_once() {
    let mut messages = vec![json!({"from": "api", "to": "database", "label": "q"}); 3];
    messages.push(json!({"from": "api", "to": "databse", "label": "q"}));
    for _ in 0..3 {
        messages.push(json!({"from": "api", "to": "api", "label": "q"}));
    }
    messages.push(json!({"from": "api", "to": "api", "label": text_of(74)}));
    let out = refused(&seq(json!({ "messages": messages })));
    assert_eq!(
        out,
        "not done: the diagram has 2 problems.\n- messages[3].to: \"databse\" is not an actor; actors: api, database, cache\n- messages[7].label: 74 characters, at most 60\nNext: correct these and call diagram_show again."
    );
}

#[test]
fn at_most_twelve_problems_are_named() {
    let messages: Vec<Value> = (0..20).map(|_| json!({"from": "nobody", "to": "api", "label": "q"})).collect();
    let out = refused(&seq(json!({ "messages": messages })));
    assert!(out.starts_with("not done: the diagram has 20 problems."), "{out}");
    assert_eq!(out.lines().filter(|l| l.starts_with("- messages[")).count(), MAX_PROBLEMS);
    assert!(out.contains("\n- and 8 more like these\n"), "{out}");
    let one = refused(&seq(json!({ "title": "" })));
    assert!(one.starts_with("not done: the diagram has 1 problem.\n"), "{one}");
}

#[test]
fn title_type_and_evidence() {
    ok(&seq(json!({ "title": text_of(80) })));
    assert_eq!(lines(&seq(json!({ "title": text_of(81) }))), ["title: 81 characters, at most 80"]);
    ok(&seq(json!({ "title": "č".repeat(80) })));
    assert!(lines(&seq(json!({ "title": "two\nlines" })))[0].contains("control character"));
    assert!(lines(&seq(json!({ "title": "a\u{202e}b" })))[0].contains("text-direction override"));
    for bad in ["\u{2067}x", "x\u{2028}y", "x\ty", "x\u{7f}"] {
        assert_eq!(lines(&seq(json!({ "title": bad }))).len(), 1, "{bad:?}");
    }
    assert_eq!(lines(&seq(json!({ "title": "  " }))), ["title: is empty, 1 to 80 characters"]);
    let later = lines(&seq(json!({ "type": "timeline" })));
    assert!(later.contains(&"type: \"timeline\" is not allowed; types: sequence, waterfall, flow".to_string()), "{later:?}");
    for t in ["timeline", "Sequence", ""] {
        assert!(refused(&seq(json!({ "type": t }))).contains("types: sequence, waterfall, flow"), "{t}");
    }
    let mut none = seq(json!({}));
    none.as_object_mut().unwrap().remove("evidence");
    assert_eq!(lines(&none), ["evidence: required; one of: measured, from_source, illustrative"]);
    assert_eq!(lines(&seq(json!({ "evidence": "guessed" }))), ["evidence: \"guessed\" is not allowed; one of: measured, from_source, illustrative"]);
    for e in EVIDENCE {
        ok(&seq(json!({ "evidence": e })));
    }
}

#[test]
fn the_limits_of_actors_and_messages() {
    let actors = |n: usize| (0..n).map(|i| json!({"id": format!("a{i}"), "label": "x"})).collect::<Vec<_>>();
    let msg = json!({"from": "a0", "to": "a1", "label": "x"});
    for (n, good) in [(1, false), (2, true), (12, true), (13, false)] {
        let v = seq(json!({ "actors": actors(n), "messages": [msg.clone()] }));
        assert_eq!(check(&v).is_ok(), good, "{n} actors: {:?}", check(&v).err());
    }
    for (n, good) in [(0, false), (1, true), (40, true), (41, false)] {
        let v = seq(json!({ "actors": actors(2), "messages": vec![msg.clone(); n] }));
        assert_eq!(check(&v).is_ok(), good, "{n} messages");
    }
    assert!(lines(&seq(json!({ "actors": actors(13), "messages": [msg.clone()] })))[0].starts_with("actors: 13 items, from 2 to 12"));
    let at = |id: usize, label: usize, sub: usize| {
        seq(json!({ "actors": [{"id": text_of(id), "label": text_of(label), "sub": text_of(sub)}, {"id": "b", "label": "b"}],
            "messages": [{"from": text_of(id), "to": "b", "label": text_of(60)}] }))
    };
    ok(&at(40, 60, 40));
    assert!(refused(&at(41, 60, 40)).contains("actors[0].id"));
    assert_eq!(lines(&at(40, 61, 40)), ["actors[0].label: 61 characters, at most 60"]);
    assert_eq!(lines(&at(40, 60, 41)), ["actors[0].sub: 41 characters, at most 40"]);
    for id in ["a b", "a/b", "é", ""] {
        let v = seq(json!({ "actors": [{"id": id, "label": "x"}, {"id": "b", "label": "x"}], "messages": [{"from": "b", "to": "b", "label": "x"}] }));
        assert!(refused(&v).contains("actors[0].id:"), "{id:?}");
    }
    ok(&seq(json!({ "actors": [{"id": "A.z_9-", "label": "x"}, {"id": "b", "label": "x"}], "messages": [{"from": "A.z_9-", "to": "A.z_9-", "label": "self"}] })));
}

#[test]
fn ids_kinds_and_references() {
    let twice = seq(json!({ "actors": [{"id": "api", "label": "a"}, {"id": "api", "label": "b"}], "messages": [{"from": "api", "to": "api", "label": "x"}] }));
    assert_eq!(lines(&twice), ["actors[1].id: \"api\" is used twice; every id is its own"]);
    let kind = seq(json!({ "messages": [{"from": "api", "to": "api", "label": "x", "kind": "reply"}] }));
    assert_eq!(lines(&kind), ["messages[0].kind: \"reply\" is not allowed; one of: call, return, async, fail"]);
    let missing = seq(json!({ "messages": [{"to": "api"}] }));
    assert_eq!(lines(&missing), ["messages[0].from: required, the id of an actor", "messages[0].label: required, 1 to 60 characters"]);
    let spans = json!([{"id": "a", "name": "a", "start": 0, "end": 1}, {"id": "a", "name": "b", "start": 0, "end": 1}, {"id": "c", "name": "c", "start": 0, "end": 1, "parent": "zz"}]);
    assert_eq!(lines(&falls(spans)), ["spans[1].id: \"a\" is used twice; every id is its own", "spans[2].parent: \"zz\" is not a span id"]);
}

#[test]
fn unknown_fields_and_fields_of_the_other_type() {
    let extra = seq(json!({ "colour": "red" }));
    assert_eq!(lines(&extra), ["\"colour\": unknown field; a diagram has title, type, evidence, source and the fields of its type"]);
    assert_eq!(lines(&seq(json!({ "unit": "ms" }))), ["unit: belongs to a waterfall; this is a sequence (actors, messages)"]);
    let mut w = falls(json!([{"id": "a", "name": "a", "start": 0, "end": 1}]));
    w["messages"] = json!([]);
    assert_eq!(lines(&w), ["messages: belongs to a sequence; this is a waterfall (unit, spans)"]);
    // A null is no field.
    ok(&seq(json!({ "unit": null })));
    let item = seq(json!({ "actors": [{"id": "api", "label": "a", "colour": 1}, {"id": "database", "label": "b"}, {"id": "cache", "label": "c"}] }));
    assert_eq!(lines(&item), ["actors[0].colour: unknown field; known: id, label, sub"]);
}

#[test]
fn a_list_sent_as_a_json_text_is_parsed_once_and_checked_the_same() {
    let text = seq(json!({ "actors": r#"[{"id":"api","label":"API"},{"id":"database","label":"DB"}]"#, "messages": r#"[{"from":"api","to":"database","label":"q"}]"# }));
    let d = ok(&text);
    assert!(matches!(&d.body, Body::Sequence { actors, messages } if actors.len() == 2 && messages.len() == 1));
    ok(&falls(json!(r#"[{"id":"a","name":"a","start":0,"end":1}]"#)));
    let bad = seq(json!({ "messages": r#"[{"from":"api","to":"nobody","label":"q"}]"# }));
    assert!(refused(&bad).contains("messages[0].to: \"nobody\""));
    for said in [json!("not json"), json!("{\"a\":1}"), json!(7), json!("\"[]\""), json!(r#""[{}]""#)] {
        assert_eq!(lines(&seq(json!({ "messages": said.clone() }))), ["messages: must be a list, or a JSON text holding one"], "{said}");
    }
}

#[test]
fn spans_and_their_times() {
    let one = |v: Value| falls(json!([v]));
    let many = |n: usize| falls(Value::Array((0..n).map(|i| json!({"id": format!("s{i}"), "name": "n", "start": 0, "end": 1})).collect()));
    ok(&many(1));
    ok(&many(200));
    assert!(refused(&many(201)).contains("spans: 201 items, from 1 to 200"));
    assert!(refused(&many(0)).contains("spans: 0 items"));
    assert_eq!(lines(&one(json!({"id": "a", "name": "n", "start": 5, "end": 4}))), ["spans[0].end: 4 is before start 5"]);
    ok(&one(json!({"id": "a", "name": "n", "start": 5, "end": 5})));
    ok(&one(json!({"id": "a", "name": "n", "start": 0, "end": 1e12})));
    for huge in [json!(1.0e12 + 1.0), json!(1.7e308), json!(1_735_460_000_000_u64)] {
        assert_eq!(
            lines(&one(json!({"id": "a", "name": "n", "start": 0, "end": huge}))),
            ["spans[0].end: must be a number from 0 to 1000000000000, counted from the common zero of the spans, not a clock time"]
        );
    }
    for bad in [json!(-1), json!("3"), json!([1])] {
        assert_eq!(lines(&one(json!({"id": "a", "name": "n", "start": bad, "end": 4}))).len(), 1, "{bad}");
    }
    assert_eq!(lines(&one(json!({"id": "a", "name": "n", "start": 0}))), ["spans[0].end: required; only a running span may leave it out"]);
    assert_eq!(lines(&one(json!({"id": "a", "name": "n", "start": 0, "status": "error"}))), ["spans[0].end: required; only a running span may leave it out"]);
    ok(&one(json!({"id": "a", "name": "n", "start": 0, "status": "running"})));
    ok(&one(json!({"id": "a", "name": "n", "start": 0, "end": 2, "status": "cancelled"})));
    assert!(refused(&one(json!({"id": "a", "name": "n", "start": 0, "end": 2, "status": "done"}))).contains("ok, error, cancelled, running"));
    assert!(refused(&one(json!({"id": "a", "start": 0, "end": 2}))).contains("spans[0].name: required, 1 to 60"));
    ok(&one(json!({"id": "a", "name": text_of(60), "start": 0, "end": 2})));
    assert_eq!(lines(&one(json!({"id": "a", "name": text_of(61), "start": 0, "end": 2}))), ["spans[0].name: 61 characters, at most 60"]);
    let mut no_unit = falls(json!([{"id": "a", "name": "n", "start": 0, "end": 1}]));
    no_unit["unit"] = json!("h");
    assert_eq!(lines(&no_unit), ["unit: \"h\" is not allowed; one of: us, ms, s"]);
}

#[test]
fn loops_in_parents_are_found_and_named_once() {
    let span = |id: &str, parent: Option<&str>| json!({"id": id, "name": "n", "start": 0, "end": 1, "parent": parent});
    assert_eq!(lines(&falls(json!([span("a", Some("a"))]))), ["spans[0].parent: the parent chain loops (a -> a)"]);
    assert_eq!(lines(&falls(json!([span("a", Some("b")), span("b", Some("a"))]))), ["spans[0].parent: the parent chain loops (a -> b -> a)"]);
    let tail = json!([span("t", Some("a")), span("a", Some("b")), span("b", Some("c")), span("c", Some("a")), span("u", Some("t"))]);
    assert_eq!(lines(&falls(tail)), ["spans[0].parent: the parent chain loops (a -> b -> c -> a)"]);
    ok(&falls(json!([span("c", Some("b")), span("b", Some("a")), span("a", None)])));
}

#[test]
fn the_input_is_at_most_64_kb() {
    let pad = |n: usize| {
        let mut v = seq(json!({}));
        v["title"] = json!(text_of(n));
        v
    };
    let base = serde_json::to_string(&pad(0)).unwrap().len();
    let fits = refused(&pad(MAX_INPUT_BYTES - base));
    assert!(fits.contains("title: ") && !fits.contains("bytes"), "at the limit the content is checked: {fits}");
    let over = refused(&pad(MAX_INPUT_BYTES - base + 1));
    assert_eq!(lines(&pad(MAX_INPUT_BYTES - base + 1)), [format!("input: {} bytes, at most {MAX_INPUT_BYTES}; draw less", MAX_INPUT_BYTES + 1)]);
    assert!(over.starts_with("not done"), "{over}");
}

#[test]
fn the_models_text_in_a_refusal_is_cut_and_escaped() {
    let out = refused(&seq(json!({ "messages": [{"from": text_of(500), "to": "api", "label": "x"}] })));
    assert!(out.contains(&format!("\"{}\"", text_of(60))) && !out.contains(&text_of(61)), "{out}");
    let out = refused(&seq(json!({ "messages": [{"from": "a\n\u{202e}b", "to": "api", "label": "x"}] })));
    assert!(out.contains("\\n\\u{202e}b") && !out.contains('\u{202e}'), "{out}");
    let out = refused(&seq(json!({ "type": text_of(100) })));
    assert!(!out.contains(&text_of(61)), "{out}");
}

#[test]
fn not_an_object() {
    for v in [json!("x"), json!([]), json!(null)] {
        assert!(refused(&v).contains("must be an object"), "{v}");
    }
}

#[test]
fn a_source_says_files_and_workflows_and_is_left_out_when_empty() {
    let source = json!([{"file": "crates/a.rs", "symbol": "run"}, {"file": "web/b.ts"}, {"workflow": "ship"}]);
    let back = serde_json::to_value(ok(&seq(json!({ "source": source })))).unwrap();
    assert_eq!(back["source"], source);
    assert_eq!(serde_json::to_value(ok(&seq(json!({ "source": source.to_string() })))).unwrap()["source"], source, "a JSON text");
    for none in [json!({}), json!({"source": []}), json!({"source": null})] {
        assert!(serde_json::to_value(ok(&seq(none))).unwrap().get("source").is_none());
    }
    ok(&seq(json!({"source": vec![json!({"file": "f".repeat(200), "symbol": "s".repeat(80)}); 12]})));
    ok(&seq(json!({"source": [{"workflow": "w".repeat(80)}, {"file": "a..b/..c"}]})));
}

#[test]
fn a_source_outside_the_project_or_of_the_wrong_shape_is_refused() {
    let one = |v: Value| lines(&seq(json!({ "source": [v] })));
    for file in ["/etc/passwd", "~/a", "../a", "a/../b", "a/..", "a\\b"] {
        let said = one(json!({ "file": file }));
        assert_eq!(said, [format!("source[0].file: {} must be a path relative to the project, with no .. and no \\", super::fields::quoted(file))]);
    }
    let either = "source[0]: takes either file (with an optional symbol) or workflow".to_string();
    assert_eq!(one(json!({})), std::slice::from_ref(&either));
    assert_eq!(one(json!({"file": "a", "workflow": "b"})), std::slice::from_ref(&either));
    assert_eq!(one(json!({"workflow": "b", "symbol": "c"})), ["source[0].symbol: belongs to a file, not to a workflow"]);
    assert_eq!(one(json!({"url": "x", "file": "a"})), ["source[0].url: unknown field; known: file, symbol, workflow"]);
    assert_eq!(one(json!({"file": "f".repeat(201)})), ["source[0].file: 201 characters, at most 200"]);
    assert_eq!(one(json!({"file": "a", "symbol": "s".repeat(81)})), ["source[0].symbol: 81 characters, at most 80"]);
    assert_eq!(one(json!({"workflow": "w".repeat(81)})), ["source[0].workflow: 81 characters, at most 80"]);
    assert_eq!(lines(&seq(json!({"source": vec![json!({"file": "a"}); 13]}))), ["source: 13 items, from 0 to 12"]);
    assert_eq!(lines(&seq(json!({"source": "a.rs"}))), ["source: must be a list, or a JSON text holding one"]);
}
