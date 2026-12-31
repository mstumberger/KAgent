//! The forms of a secret that a model of a deep audit never sees (security-checks.md section 21.3, rule A2): one row per form. Every value is
//! put together at run time.

use std::collections::BTreeSet;

use super::code_patterns::scan;
use super::deep_secrets::{values, without_secrets};

/// The lines of one file that a model is shown, when `path` with `text` is the whole repository.
fn shown(path: &str, text: &str) -> Vec<String> {
    let mut known = BTreeSet::new();
    values(text, path, &mut known);
    without_secrets(text, path, &known).into_iter().flatten().map(str::to_string).collect()
}

#[test]
fn every_form_of_a_secret_is_left_out() {
    let odd = ["Bl$ue", "<Do{or", " 7"].concat();
    let (short, word) = (["hun", "ter2"].concat(), ["sword", "fish"].concat());
    let pem = ["LS0tLS1CRU", "dJTiBSU0EgUFJJ"].concat();
    let long = "QUJDRGVm".repeat(6);
    let rows: Vec<(&str, String)> = vec![
        // A value as the next argument.
        ("wp-config.php", format!("define('DB_PASSWORD', '{short}');")),
        ("wp-config.php", format!("define( \"DB_PASSWORD\" , \"{odd}\" );")),
        ("conf.py", format!("os.environ.setdefault('API_TOKEN', '{short}')")),
        // Between tags.
        ("conf.xml", format!("<password>{short}</password>")),
        ("conf.xml", format!("<db:dbPassword type=\"plain\"><![CDATA[{short}]]></db:dbPassword>")),
        ("web.config", format!("<add key=\"DbPassword\" value=\"{short}\"/>")),
        // `pass` alone, and a quoted value with anything in it.
        ("settings.py", format!("    'PASS': '{short}',")),
        ("a.js", format!("const secret = `{odd}`")),
        ("a.rb", format!("password => \"{odd}\"")),
        ("a.go", format!("password := \"{odd}\"")),
        ("a.py", format!("password = \"a\\\"{odd}\"")),
        ("a.ts", format!("if (password !== \"{word}\") return")),
        // Without quotes, in every file that is no source code.
        ("Dockerfile", format!("ENV DB_PASSWORD={short}")),
        ("Dockerfile", format!("ENV A=1 DB_PASSWORD={short} B=2")),
        ("Dockerfile", format!("ENV DB_PASSWORD {short}")),
        ("mysql.cnf", format!("password = {short}")),
        ("prod.tfvars", format!("db_password={short}")),
        ("shop.service", format!("Environment=\"DB_PASSWORD={short}\"")),
        ("README.md", format!("- Password: `{short}`")),
        ("README.md", format!("docker run -e DB_PASS=p${short} shop")),
        ("run.sh", format!("mysqldump --password {short} shop")),
        ("Jenkinsfile", format!("DB_TOKEN={short}")),
        // The password of an address, in a lockfile too.
        ("yarn.lock", format!("  resolved \"https://bot:{short}@npm.example.org/a.tgz\"")),
        ("Cargo.lock", format!("source = \"registry+https://bot:{short}@crates.example.org/index\"")),
        ("a.py", format!("url = 'redis://:{short}@cache/0'")),
        // A private key in base64, and values of names that end in `key-data` or `.key`.
        ("a.yaml", format!("  data: {pem}{long}")),
        ("a.py", format!("K = '{pem}{long}'")),
        ("cluster.yaml", format!("    client-key-data: {long}")),
        ("secret.yaml", format!("  tls.key: {long}")),
        ("a.ts", format!("const c = {{ \"tls.key\": \"{long}\" }}")),
    ];
    for (path, line) in &rows {
        assert_eq!(shown(path, &format!("first = 1\n{line}\nlast = 1")), ["first = 1", "last = 1"], "{path}: {line}");
    }
}

#[test]
fn a_value_is_left_out_where_no_name_tells_it() {
    let (word, odd) = (["sword", "fish"].concat(), ["Bl$ue", "<Do{or", " 7"].concat());
    for (path, line, value) in [("a.py", format!("password = '{word}'"), &word), ("a.php", format!("define('DB_PASS', '{odd}')"), &odd), ("Dockerfile", format!("ENV DB_PASSWORD={word}"), &word), ("a.xml", format!("<password>{word}</password>"), &word)] {
        assert_eq!(shown(path, &format!("{line}\nconnect(\"root\", \"{value}\")\nlast = 1")), ["last = 1"], "{path}: {line}");
    }
}

#[test]
fn code_that_holds_no_secret_stays_readable() {
    for (path, line) in [
        ("a.rs", "let tokens: Vec<Token> = Vec::new();"),
        ("a.py", "password = request.form.get(name)"),
        ("a.ts", "if (event.key === \"Enter\") submit()"),
        ("a.py", "passenger = 'John Smith'"),
        ("a.yml", "password: ${DB_PASSWORD}"),
        ("Dockerfile", "ENV DB_PASSWORD=$DB_PASSWORD"),
        ("a.py", "url = 'https://example.org/a@b'"),
        ("README.md", "Set the token in your shell first."),
    ] {
        assert_eq!(shown(path, line), [line], "{path}");
    }
    // The line of a telling name goes, but a plain word of it does not take the other lines that speak of it.
    for (path, line, other) in [
        ("a.py", "token = 'access_token'", "claims = body['access_token']"),
        ("a.py", "token_type = 'authorization_code'", "grant('authorization_code')"),
        ("a.js", "send(token, 'application/json')", "accept('application/json')"),
        ("README.md", "Password: required", "Every field is required"),
    ] {
        assert_eq!(shown(path, &format!("{line}\n{other}")), [other], "{path}: {line}");
    }
}

#[test]
fn the_code_check_reports_what_it_did_before() {
    // Forms that only the audit leaves out: section 16 names none of them.
    let short = ["hun", "ter2"].concat();
    for (path, line) in [("wp-config.php", format!("define('DB_PASSWORD', '{short}');")), ("Dockerfile", format!("ENV DB_PASSWORD={short}")), ("yarn.lock", format!("resolved \"https://bot:{short}@npm.example.org/a.tgz\"")), ("a.xml", format!("<password>{short}</password>"))] {
        assert!(scan(&line, path).is_empty(), "{path}: {line}");
    }
}
