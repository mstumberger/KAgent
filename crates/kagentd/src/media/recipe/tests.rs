use super::*;

fn recipe(json: serde_json::Value) -> Result<Option<Recipe>, String> {
    parse(&format!("Some text.\n\n```recipe\n{json}\n```\n"))
}

fn icon() -> Recipe {
    recipe(json!({"tool": "create_image", "settings": {"size": "1024x1024", "n": 2}, "template": "A flat icon of {{subject}} in {{style}}",
                  "variables": [{"name": "subject", "required": true, "description": "what it shows"}, {"name": "style", "default": "blue"}]}))
    .unwrap()
    .unwrap()
}

fn vals(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn a_body_without_a_block_is_an_ordinary_skill_and_one_with_a_block_is_a_recipe() {
    assert_eq!(parse("Just text\n```rust\nfn x() {}\n```"), Ok(None));
    let r = icon();
    assert_eq!((r.tool, r.settings.n, r.variables.len()), (RecipeTool::CreateImage, Some(2), 2));
    assert_eq!(parse(&r.skill_body("flat-icon", "A flat icon.")), Ok(Some(r)), "what the page writes is read back");
}

#[test]
fn every_wrong_block_is_refused_with_its_reason() {
    for (json, why) in [
        (json!({"tool": "shell", "template": "x"}), "not valid"),
        (json!({"tool": "create_image", "template": "x", "price": {"unit": "image", "amount": "0", "currency": "USD"}}), "price"),
        (json!({"tool": "create_image", "template": "x", "cost": "0"}), "cost"),
        (json!({"tool": "create_image", "template": ""}), "1 to 4000"),
        (json!({"tool": "create_image", "template": "a {{nope}}"}), "no variable 'nope'"),
        (json!({"tool": "create_image", "template": "a {{ x }}", "variables": [{"name": "x"}]}), "is not a place"),
        (json!({"tool": "create_image", "template": "a {{x}", "variables": [{"name": "x"}]}), "never closed"),
        (json!({"tool": "create_image", "template": "a }} {{x}}", "variables": [{"name": "x"}]}), "no `{{`"),
        (json!({"tool": "create_image", "template": "a {{x}} }}", "variables": [{"name": "x"}]}), "no `{{`"),
        (json!({"tool": "create_image", "template": "{{file:/etc/passwd}}"}), "is not a place"),
        (json!({"tool": "create_image", "template": "x", "variables": [{"name": "X"}]}), "lowercase"),
        (json!({"tool": "create_image", "template": "x", "variables": [{"name": "a"}, {"name": "a"}]}), "twice"),
        (json!({"tool": "create_image", "template": "x", "settings": {"size": "9x9"}}), "not offered"),
        (json!({"tool": "create_image", "template": "x", "settings": {"n": 9}}), "1 to 4"),
        (json!({"tool": "create_image", "template": "x", "settings": {"voice": "nova"}}), "create_audio"),
        (json!({"tool": "create_image", "template": "x", "model": "flux"}), "provider::model"),
        (json!({"tool": "create_audio", "template": "x", "model": "a::b"}), "speech uses the provider"),
        (json!({"tool": "create_audio", "template": "x", "settings": {"size": "1024x1024"}}), "create_image"),
    ] {
        let err = recipe(json.clone()).err().unwrap_or_else(|| panic!("{json} must be refused"));
        assert!(err.contains(why), "{json}: {err}");
    }
    let nine: Vec<_> = (0..9).map(|i| json!({"name": format!("v{i}")})).collect();
    assert!(recipe(json!({"tool": "create_image", "template": "x", "variables": nine})).unwrap_err().contains("at most 8"));
    assert!(parse("```recipe\n{}\n```\n```recipe\n{}\n```").unwrap_err().contains("two recipe blocks"));
    assert!(parse("```recipe\n{}").unwrap_err().contains("not closed"));
}

#[test]
fn a_template_is_filled_as_plain_text_in_one_pass() {
    let r = icon();
    assert_eq!(r.render(&vals(&[("subject", "a fox")])).unwrap(), "A flat icon of a fox in blue", "a default fills a variable left out");
    assert_eq!(r.render(&vals(&[("subject", "a fox"), ("style", "  ")])).unwrap(), "A flat icon of a fox in blue", "an empty value is the default");
    // Values that look like a template, a path or a command are only characters: nothing is read, nothing is run, nothing is filled twice.
    for evil in ["{{style}}", "{{ subject }}", "}} {{", "../../etc/passwd", "~/.ssh/id_rsa", "$HOME ${HOME} `id` $(id)", "{{file:/etc/passwd}}", "%s %n \\x00"] {
        let out = r.render(&vals(&[("subject", evil), ("style", "red")])).unwrap();
        assert_eq!(out, format!("A flat icon of {evil} in red"), "{evil}");
    }
    assert_eq!(r.render(&vals(&[("subject", "a\u{0}b\u{7}c\nd")])).unwrap(), "A flat icon of abc\nd in blue", "control characters go, a newline stays");
}

#[test]
fn a_missing_required_variable_an_unknown_one_and_a_long_one_refuse_the_run() {
    let r = icon();
    assert!(r.render(&vals(&[])).unwrap_err().contains("'subject' is required: what it shows"));
    assert!(r.render(&vals(&[("subject", "x"), ("colour", "red")])).unwrap_err().contains("no variable 'colour'"));
    assert!(r.render(&vals(&[("subject", &"x".repeat(1001))])).unwrap_err().contains("longer than 1000"));
}

#[test]
fn the_input_of_the_tool_has_the_settings_of_the_recipe() {
    let r = icon();
    assert_eq!(r.tool_input("p"), json!({"prompt": "p", "size": "1024x1024", "n": 2}));
    let a = recipe(json!({"tool": "create_audio", "settings": {"voice": "nova"}, "template": "Hello {{who}}", "variables": [{"name": "who"}]})).unwrap().unwrap();
    assert_eq!(a.tool_input("Hello Ana"), json!({"text": "Hello Ana", "voice": "nova"}));
    assert!(a.skill_body("greeting", "Says hello.").contains("call the tool `recipe_run`"));
}
