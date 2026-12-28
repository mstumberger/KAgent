use super::*;

fn field(name: &str, pointer: &str, r#type: FieldType, required: bool) -> Field {
    Field { name: name.into(), pointer: pointer.into(), r#type, required }
}

fn contract() -> OutputContract {
    OutputContract {
        format: Format::Json,
        fields: vec![field("verdict", "/verdict", FieldType::String, true), field("risk", "/risk", FieldType::Integer, true), field("note", "/more/note", FieldType::String, false)],
    }
}

#[test]
fn every_type_is_found_by_its_pointer_and_checked() {
    let types = [FieldType::String, FieldType::Number, FieldType::Integer, FieldType::Boolean, FieldType::Array, FieldType::Object];
    let values = [json!("a"), json!(1.5), json!(2), json!(true), json!([1]), json!({"k": 1})];
    for (i, t) in types.iter().enumerate() {
        let c = OutputContract { format: Format::Json, fields: vec![field("x", "/a~1b/0", *t, true)] };
        for (j, v) in values.iter().enumerate() {
            let got = extract(&json!({ "a/b": [v] }).to_string(), &c);
            // An integer is a number too.
            let fits = i == j || (*t == FieldType::Number && j == 2);
            assert_eq!(got.valid(), fits, "{t:?} {v}: {got:?}");
            assert_eq!(got.fields["x"], if fits { v.clone() } else { Value::Null });
            assert_eq!(got.missing.is_empty(), fits);
        }
    }
    let wrong = extract(r#"{"verdict": "pass", "risk": "high"}"#, &contract());
    assert_eq!(wrong.problems, ["risk: expected integer, found string"]);
}

#[test]
fn a_fenced_block_and_bare_json_are_both_read() {
    let want = json!("pass");
    for answer in ["Here is what I found.\n\n```json\n{\"verdict\": \"pass\", \"risk\": 2}\n```\n", "  {\"verdict\": \"pass\", \"risk\": 2}\n", "```JSON\n{\"verdict\": \"pass\", \"risk\": 2}\n```\n```json\n{\"verdict\": \"later\"}\n```"] {
        let got = extract(answer, &contract());
        assert!(got.valid(), "{answer}: {got:?}");
        assert_eq!(got.fields["verdict"], want);
    }
}

#[test]
fn text_after_the_json_without_a_block_is_not_json() {
    let got = extract("{\"verdict\": \"pass\", \"risk\": 2}\nThat is all.", &contract());
    assert_eq!(got.problems, ["the answer is not one JSON value"]);
    assert_eq!(got.missing, ["verdict", "risk", "note"]);
}

#[test]
fn missing_stays_null_and_is_listed() {
    let got = extract(r#"{"verdict": null}"#, &contract());
    assert_eq!(got.fields, BTreeMap::from([("note".to_string(), Value::Null), ("risk".into(), Value::Null), ("verdict".into(), Value::Null)]));
    assert_eq!(got.missing, ["verdict", "risk", "note"]);
    // The optional one is listed but is no problem.
    assert_eq!(got.problems, ["verdict: missing", "risk: missing"]);
}

#[test]
fn the_schema_has_the_shape_of_the_pointers() {
    assert_eq!(
        schema(&contract()),
        json!({ "type": "object", "required": ["risk", "verdict"], "properties": {
            "verdict": { "type": "string" },
            "risk": { "type": "integer" },
            "more": { "type": "object", "required": [], "properties": { "note": { "type": "string" } } },
        }})
    );
    let list = OutputContract { format: Format::Json, fields: vec![field("first", "/items/0/id", FieldType::Integer, true)] };
    assert_eq!(schema(&list)["properties"]["items"], json!({ "type": "array", "items": { "type": "object", "required": ["id"], "properties": { "id": { "type": "integer" } } } }));
}

#[test]
fn a_bad_contract_is_refused() {
    assert_eq!(check(&contract()), Ok(()));
    let with = |fields: Vec<Field>| check(&OutputContract { format: Format::Json, fields }).unwrap_err();
    let many = (0..21).map(|i| field(&format!("f{i}"), "/a", FieldType::String, true)).collect();
    assert_eq!(with(many), "output: 1 to 20 fields, not 21");
    assert_eq!(with(vec![]), "output: 1 to 20 fields, not 0");
    for name in ["Bad", "1a", "a-b", "", &"a".repeat(41)] {
        assert!(with(vec![field(name, "/a", FieldType::String, true)]).contains("is not valid"), "{name}");
    }
    let long = format!("/{}", "a".repeat(MAX_POINTER_CHARS));
    for pointer in ["a", "/a~2", "/a~", "/a\nb", long.as_str()] {
        assert!(with(vec![field("a", pointer, FieldType::String, true)]).contains("JSON pointer"), "{pointer}");
    }
    assert_eq!(with(vec![field("a", "/a", FieldType::String, true), field("a", "/b", FieldType::String, true)]), "output: the field 'a' is there twice");
    assert!(serde_json::from_value::<OutputContract>(json!({"format": "json", "fields": [], "extra": 1})).is_err());
    assert!(serde_json::from_value::<OutputContract>(json!({"format": "yaml", "fields": []})).is_err());
    let f: Field = serde_json::from_value(json!({"name": "a", "pointer": "/a", "type": "string"})).unwrap();
    assert!(f.required, "required by default");
}
