//! Every written form of a password, a token and a key, in a text and under a key (workflows.md section 33.4). The values are made up.

use serde_json::{json, Value};

use super::super::scrub::{put_back, Scrubber};

/// (what is written, the part that must not stay)
const IN_A_TEXT: [(&str, &str); 59] = [
    ("DB_PASSWORD=hunter22", "hunter22"),
    ("export GITHUB_TOKEN=abcd1234", "abcd1234"),
    (r#"the body was {"password": "hunter22"} and"#, "hunter22"),
    ("accessToken: abcd1234", "abcd1234"),
    ("clientSecret: abcd1234", "abcd1234"),
    ("passwd: hunter22", "hunter22"),
    ("Authorization: Bearer abcd1234", "abcd1234"),
    ("curl -H 'Authorization: Basic dXNlcjpwdw==' x", "dXNlcjpwdw"),
    ("git clone https://someone:hunter22@example.test/r.git", "hunter22"),
    ("GET https://example.test/cb?access_token=abcd1234&x=1", "abcd1234"),
    ("glpat-abcdEFGH1234", "abcdEFGH1234"),
    ("github_pat_abcdEFGH1234", "abcdEFGH1234"),
    ("gho_abcdEFGH1234", "abcdEFGH1234"),
    ("AIzaSyA-abcdefghij0123456789", "abcdefghij0123456789"),
    ("post to https://hooks.slack.com/services/T000/B000/xyzw now", "T000/B000/xyzw"),
    ("psql --password hunter22 -h db", "hunter22"),
    ("x-api-key: abcd1234", "abcd1234"),
    ("SECRET_KEY=django-insecure-x1%y2", "django-insecure"),
    ("SECRET_KEY_BASE=hunter22", "hunter22"),
    ("secretKey: hunter22", "hunter22"),
    ("DB_PASSWORD_PROD=hunter22", "hunter22"),
    ("API_KEY_LIVE=hunter22", "hunter22"),
    (r#"curl -d "{\"password\":\"hunter22\"}" x"#, "hunter22"),
    (r#"{\"password\": \"hunter22\"}"#, "hunter22"),
    (r#"password := "hunter22""#, "hunter22"),
    (r#"password: str = "hunter22""#, "hunter22"),
    (r#"const password: string = "hunter22";"#, "hunter22"),
    (r#"password: "correct horse battery""#, "horse battery"),
    ("mysql --password 'correct horse' -h db", "horse"),
    ("password: |\n  hunter22\nnext: 1", "hunter22"),
    ("<password>hunter22</password>", "hunter22"),
    ("body=password%3Dhunter22", "hunter22"),
    ("**password**: hunter22", "hunter22"),
    ("Authorization: token hunter22", "hunter22"),
    ("passphrase: hunter22", "hunter22"),
    ("SMTP_PWD=hunter22", "hunter22"),
    ("private_key: abcd1234", "abcd1234"),
    ("\"privateKey\": \"abcd1234\"", "abcd1234"),
    ("aws credential = abcd1234", "abcd1234"),
    ("authorization=abcd1234", "abcd1234"),
    ("Cookie: theme=dark; sid=abcd1234", "abcd1234"),
    (r#"{"name":"DB_PASSWORD","value":"hunter22"}"#, "hunter22"),
    (r#"{\"name\": \"API_TOKEN\", \"value\": \"hunter22\"}"#, "hunter22"),
    ("mysql --passwd hunter22", "hunter22"),
    ("https://discord.com/api/webhooks/123456789012/aBcD-efGh_1234", "aBcD-efGh_1234"),
    ("https://example.test/blob?sv=1&sig=abcd%2Fefgh", "abcd%2Fefgh"),
    ("https://example.test/cb?code=abcd1234", "abcd1234"),
    ("https://api.telegram.org/bot123456789:AAHabcdefghij-klmnop_qrstuv/getMe", "AAHabcdefghij"),
    ("postgres://app:pa/ss9word@db.example.test/x", "ss9word"),
    ("https://example.test/hook/Ab3dEf6hIj9lMn2pQr5tUv8x-Yz1_Cd4fGh7j", "Ab3dEf6hIj9lMn2p"),
    ("https://example.test/d/0123456789abcdef0123456789abcdef", "0123456789abcdef0123"),
    ("MIIEowIBAAKC\nAQEA0\n-----END RSA PRIVATE KEY-----\n", "MIIEowIBAAKC"),
    ("- name: DB_PASSWORD\n  value: hunter22", "hunter22"),
    (r#"{"value":"hunter22","name":"DB_PASSWORD"}"#, "hunter22"),
    ("DB_PASS=hunter22", "hunter22"),
    ("pass: hunter22", "hunter22"),
    ("curl -u bob:hunter22 https://example.test/x", "hunter22"),
    ("wget --user bob:hunter22 x", "hunter22"),
    ("password: correct horse battery", "horse battery"),
];

const UNDER_A_KEY: [&str; 15] = ["password", "dbPassword", "DB_PASSWORD", "accessToken", "access-token", "client_secret", "clientSecret", "apiKey", "passwd", "passphrase", "pwd", "private_key", "privateKey", "credential", "Set-Cookie"];

fn exported(value: Value) -> String {
    let mut scrubber = Scrubber::new(None, Vec::new());
    String::from_utf8(scrubber.json(value).unwrap().bytes().to_vec()).unwrap()
}

#[test]
fn each_form_is_removed_from_a_text() {
    let mut left = Vec::new();
    for (written, secret) in IN_A_TEXT {
        let mut scrubber = Scrubber::new(None, Vec::new());
        let file = String::from_utf8(scrubber.text(written).bytes().to_vec()).unwrap();
        if file.contains(secret) || exported(json!({"tail": written})).contains(secret) {
            left.push(written);
        }
    }
    assert_eq!(left, Vec::<&str>::new());
}

#[test]
fn a_value_under_a_key_that_names_a_secret_is_removed() {
    let left: Vec<&str> = UNDER_A_KEY.into_iter().filter(|key| exported(json!({"a": {*key: "pw42"}})).contains("pw42")).collect();
    assert_eq!(left, Vec::<&str>::new());
}

#[test]
fn a_number_under_a_token_and_a_value_named_beside_it_are_removed() {
    let out = exported(json!({"token": 482913, "apiToken": 482914, "tokens": 1200, "env": {"name": "DB_PASSWORD", "value": "pw42"}, "flags": ["--passwd", "pw43"]}));
    assert!(!out.contains("48291") && !out.contains("pw4") && out.contains("1200"), "{out}");
}

#[test]
fn an_ordinary_address_stays() {
    let text = "see http://localhost:8080/a@b and https://example.test/o/r/commit/0123456789abcdef0123456789abcdef01234567?page=2";
    let mut scrubber = Scrubber::new(None, Vec::new());
    assert_eq!(String::from_utf8(scrubber.text(text).bytes().to_vec()).unwrap(), text);
}

#[test]
fn an_ordinary_text_and_an_ordinary_key_stay() {
    let text = "Set the password in Settings; the tokenizer reads https://example.test/docs and git@example.test:r.git";
    let out = exported(json!({"title": text, "inputTokens": 1200, "key": "KA-1"}));
    assert!(out.contains(text) && out.contains("1200") && out.contains("KA-1"), "{out}");
}

#[test]
fn a_relative_path_stays_and_one_with_a_secret_part_does_not() {
    let path = "crates/kagentd/src/runs/export/collect.rs";
    let text = format!("edit {path}:12, then \"{path}\".");
    let secret = "config/aB3dE6gH9jK2mN5pQ8sT1vW4yZ7bC0dF/settings.json";
    let mut scrubber = Scrubber::new(None, Vec::new());
    assert_eq!(String::from_utf8(scrubber.text(&text).bytes().to_vec()).unwrap(), text);
    let out = exported(json!({"a": text, "b": format!("see {secret}")}));
    assert!(out.contains(path) && !out.contains("aB3dE6gH9jK2"), "{out}");
}

#[test]
fn a_word_that_only_holds_pass_and_a_user_and_group_stay() {
    let text = "compass: northward; tests bypass: enabled; curl -s x && docker run -u 1000:1000 img";
    let mut scrubber = Scrubber::new(None, Vec::new());
    assert_eq!(String::from_utf8(scrubber.text(text).bytes().to_vec()).unwrap(), text);
}

#[test]
fn many_kept_paths_go_back_in_one_pass() {
    let kept: Vec<String> = (0..60_000).map(|n| format!("crates/kagentd/src/runs/export/file{n}.rs")).collect();
    let marked: String = (0..kept.len()).map(|n| format!("\u{1}kept-path-{n}\u{1}\n")).collect();
    let started = std::time::Instant::now();
    let out = put_back(&marked, &kept);
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    assert!(out.ends_with("file59999.rs\n") && !out.contains('\u{1}'));
}

#[test]
fn a_count_of_tokens_stays() {
    let text = r#"inputTokens: 1200, "inputTokens": 1200 and max_tokens=4096"#;
    let mut scrubber = Scrubber::new(None, Vec::new());
    assert_eq!(String::from_utf8(scrubber.text(text).bytes().to_vec()).unwrap(), text);
}

#[test]
fn signatures_and_bots_outside_a_whole_address_are_removed() {
    for written in [
        "GET /blob?sv=1&sig=planted%2Fsig",
        "https:\\/\\/example.test\\/cb?x=1&code=planted99",
        "https:\\/\\/hooks.slack.com\\/services\\/T0\\/B0\\/planted99",
        "https://api.telegram.org/botplanted9/getMe",
    ] {
        let mut scrubber = Scrubber::new(None, Vec::new());
        let out = String::from_utf8(scrubber.text(written).bytes().to_vec()).unwrap();
        assert!(!out.contains("planted"), "{written}: {out}");
    }
}
