use super::*;

/// Made up here, from pieces: no secret-shaped literal in the source.
fn token() -> String {
    ["9f3c", "71ab", "e04d", "58c2", "b6a7", "1d90", "4e2f", "c385"].concat()
}

fn table(value: &str) -> Table {
    Table::new(&[Secret { label: "the router's password".into(), value: value.into() }])
}

const PUT: &str = "<redacted: the router's password>";

#[test]
fn a_whole_secret_goes_wherever_it_stands() {
    let t = table(&token());
    assert_eq!(t.mask(&format!("a={}\nb", token())), format!("a={PUT}\nb"));
    assert_eq!(t.mask(&format!("{0}{0}", token())), PUT, "two in a row are one place");
    assert_eq!(t.mask("nothing here"), "nothing here");
}

#[test]
fn every_part_of_eight_characters_goes_and_shorter_ones_stay() {
    let (t, s) = (table(&token()), token());
    for n in 8..=s.len() {
        for from in 0..=s.len() - n {
            let out = t.mask(&format!("x {} y", &s[from..from + n]));
            assert_eq!(out, format!("x {PUT} y"), "{n} characters from {from}");
        }
    }
    assert!(t.mask(&s[..7]).contains(&s[..7]), "the limit the spec names");
}

#[test]
fn a_shorter_password_is_hidden_from_half_its_length() {
    let pass = ["Corr", "ect-", "h0rs"].concat();
    let t = table(&pass);
    assert_eq!(t.mask(&format!("user={}", &pass[..6])), format!("user={PUT}"));
    assert_eq!(t.mask(&format!("({pass})")), format!("({PUT})"));
    assert_eq!(t.mask("horses"), "horses");
}

#[test]
fn a_very_short_secret_only_where_it_stands_alone() {
    let t = table("ab12");
    assert_eq!(t.mask("pin ab12, xab12x"), format!("pin {PUT}, xab12x"));
    assert_eq!(table("abc").mask("abc"), "abc", "too short to hide, said in the spec");
}

#[test]
fn the_encoded_forms_go_too() {
    let (t, s) = (table(&token()), token());
    let hex: String = s.bytes().map(|b| format!("{b:02x}")).collect();
    assert_eq!(t.mask(&hex), PUT);
    assert_eq!(t.mask(&hex.to_uppercase()), PUT);
    for before in ["", "a", "ab", "abc"] {
        let mut bytes = format!("{before}{s}").into_bytes();
        bytes.resize(bytes.len().div_ceil(3) * 3, b'\n');
        let coded = base64(&bytes);
        let out = t.mask(&coded);
        assert!(out.contains(PUT) && out.len() < PUT.len() + 16, "{before:?}: {out}");
    }
    let odd = ["p/ss", "w&rd", "+x\"y"].concat();
    let t = table(&odd);
    assert_eq!(t.mask("p%2Fssw%26rd%2Bx%22y"), PUT);
    assert_eq!(t.mask(&serde_json::json!({ "k": odd }).to_string()), format!("{{\"k\":\"{PUT}\"}}"));
}

#[test]
fn characters_stay_whole_beside_a_hidden_part() {
    let pass = ["gésl", "o-čž", "š12"].concat();
    let t = table(&pass);
    assert_eq!(t.mask(&format!("é{pass}é")), format!("é{PUT}é"));
    let part: String = pass.chars().skip(1).collect();
    assert!(t.mask(&part).contains(PUT));
}

#[test]
fn a_json_credential_gives_its_values_and_not_its_addresses() {
    let secret = ["Zq8", "vN2", "kLw0", "tR"].concat();
    let json = serde_json::json!({"origin": "https://jira.example.org", "token": format!("Bearer {secret}"), "file": "/home/x/y"}).to_string();
    assert_eq!(values(&json, Leaves::All), std::slice::from_ref(&secret));
    let named = serde_json::json!({"account": "someone@example.org", "refresh_token": secret, "apiKeyRef": "secret-service"}).to_string();
    assert_eq!(values(&named, Leaves::Named), [secret]);
    assert_eq!(values("  plain-pass \n", Leaves::All), ["plain-pass"]);
}

#[test]
fn a_noted_secret_and_a_changed_list_are_known_at_the_next_text() {
    let now = Arc::new(Mutex::new(vec![]));
    let list = now.clone();
    // No file of this machine is read here (`tests/refused_credentials.rs` has made-up ones).
    let m = Masker { files: Vec::new, ..Masker::new(move || list.lock().unwrap().clone()) };
    let key = ["prov", "ider", "-key", "-one"].concat();
    assert_eq!(m.mask(&key), key);
    now.lock().unwrap().push(Secret { label: "a provider key".into(), value: key.clone() });
    assert_eq!(m.mask(&key), "<redacted: a provider key>");
    let kept = ["from", "-the-", "key", "ring"].concat();
    note("KAgent Jira", &kept);
    assert_eq!(m.mask(&kept), "<redacted: KAgent Jira>");
}

#[test]
fn a_secret_is_never_in_its_debug_text() {
    let s = Secret { label: "x".into(), value: token() };
    assert_eq!(format!("{s:?}"), "Secret(x)");
}

/// Security review of 2026-12-27 (H3): a record holds more than secrets, and only the fields that hold one are hidden.
#[test]
fn only_the_secret_fields_of_a_record_are_noted() {
    let made = |n: &str| ["mAde", "0f", n, "Zx81", "qLw7"].concat();
    let (refresh, access, client) = (made("refr"), made("accs"), made("clnt"));
    note("a calendar", &serde_json::json!({"clientSecret": client, "refreshToken": refresh, "account": "someone.known@example.org"}).to_string());
    let record = serde_json::json!({"srv": {
        "mcpOrigin": "https://mcp.example.org", "approved": ["https://auth.example.org"],
        "meta": {"issuer": "https://auth.example.org", "tokenEndpoint": "https://auth.example.org/t", "resource": "x-resource", "scopes": ["read:everything", "offline_access"], "version": "2025-06-18"},
        "client": {"id": "public-client-id", "secret": client, "byHand": true},
        "tokens": {"access": access, "refresh": refresh, "tokenType": "bearer", "expiresAt": 1},
    }});
    note("a sign-in", &record.to_string());
    let m = Masker { files: Vec::new, ..Masker::new(Vec::new) };
    let plain = "someone.known@example.org 2025-06-18 read:everything offline_access public-client-id x-resource bearer https://auth.example.org/t";
    assert_eq!(m.mask(plain), plain);
    for secret in [&refresh, &access, &client] {
        assert!(m.mask(secret).starts_with("<redacted: ") && !m.mask(secret).contains(&secret[..4]), "whole");
        assert!(m.mask(&secret[2..11]).starts_with("<redacted: "), "a piece");
    }
}

#[test]
fn a_placeholder_is_no_secret_and_an_address_beside_one_is_none_either() {
    for word in ["none", "ollama", "Ollama", "lm-studio", "not-needed", "no-key-required"] {
        assert_eq!(table(word).mask(&format!("the {word} of today")), format!("the {word} of today"));
    }
    let secret = ["Jr4", "tOk", "En9", "Qq2"].concat();
    note("Jira", &format!("https://jira.known.example\n{secret}"));
    let m = Masker { files: Vec::new, ..Masker::new(Vec::new) };
    assert_eq!(m.mask("see https://jira.known.example/browse/X-1"), "see https://jira.known.example/browse/X-1");
    assert_eq!(m.mask(&secret), "<redacted: Jira>");
}

#[test]
fn a_file_of_the_owners_own_values_is_hidden_whatever_their_names() {
    let dir = tempfile::tempdir().unwrap();
    let value = ["pAt", "9xK", "2mV", "77"].concat();
    let file = |name: &str, v: serde_json::Value| {
        std::fs::write(dir.path().join(name), v.to_string()).unwrap();
        of_file(&dir.path().join(name), "x").into_iter().map(|s| s.value).collect::<Vec<_>>()
    };
    assert_eq!(file("mcp.secret", serde_json::json!({"srv": {"env": {"GITHUB_PAT": value}, "headers": {}}})), std::slice::from_ref(&value));
    assert_eq!(file("mcp-oauth.secret", serde_json::json!({"srv": {"meta": {"version": "2025-06-18"}, "tokens": {"access": value}}})), [value]);
}

/// remote.md section 3.3: the Gateway's keys are PEM files. The key is hidden; the lines every PEM file has and a certificate are not.
#[test]
fn of_a_pem_file_only_the_private_key_is_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let body = ["Q2h4Tm90QVJl", "YWxLZXlKdXN0", "TWFkZVVwVGV4"].join("\n");
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\n");
    let cert = "-----BEGIN CERTIFICATE-----\nTUlJQk1hZGVVcENlcnQ=\n-----END CERTIFICATE-----\n";
    std::fs::write(dir.path().join("tls.key"), format!("{cert}{pem}")).unwrap();
    std::fs::write(dir.path().join("tls.crt"), cert).unwrap();
    assert_eq!(of_file(&dir.path().join("tls.crt"), "a key"), Vec::new());
    let found = of_file(&dir.path().join("tls.key"), "a key");
    assert_eq!(found.iter().map(|s| s.value.as_str()).collect::<Vec<_>>(), [body.as_str()]);
    let table = Table::new(&found);
    let said = table.mask(&pem);
    assert!(said.starts_with("-----BEGIN PRIVATE KEY-----") && said.contains("<redacted: a key>") && !said.contains("TWFkZVVw"), "{said}");
    assert_eq!(table.mask(cert), cert);
    // The list of the Paired devices holds public keys and names.
    std::fs::write(dir.path().join("remote-devices.json"), r#"{"devices":[{"tlsKey":"MFkwEwYHKoZIzj0C"}]}"#).unwrap();
    assert_eq!(of_file(&dir.path().join("remote-devices.json"), "x"), Vec::new());
}
