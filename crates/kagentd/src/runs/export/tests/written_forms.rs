//! Every written form of a password, a token and a key, in a text and under a key (workflows.md section 33.4). The values are made up.

use serde_json::{json, Value};

use super::super::scrub::Scrubber;

/// (what is written, the part that must not stay)
const IN_A_TEXT: [(&str, &str); 34] = [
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
];

const UNDER_A_KEY: [&str; 9] = ["password", "dbPassword", "DB_PASSWORD", "accessToken", "access-token", "client_secret", "clientSecret", "apiKey", "passwd"];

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
fn an_ordinary_text_and_an_ordinary_key_stay() {
    let text = "Set the password in Settings; the tokenizer reads https://example.test/docs and git@example.test:r.git";
    let out = exported(json!({"title": text, "inputTokens": 1200, "key": "KA-1"}));
    assert!(out.contains(text) && out.contains("1200") && out.contains("KA-1"), "{out}");
}
