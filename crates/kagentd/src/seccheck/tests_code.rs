//! The code checks (security-checks.md sections 16.2 and 16.6): the shapes, and a made-up secret that is found and then nowhere.
//! Every secret here is put together at run time, so this file holds none.

use super::code::{hmac, NO_SANDBOX};
use super::code_findings::fingerprint;
use super::code_patterns::{entropy, redact_keeping_markers, scan, ENTROPY_MIN};

/// A made-up key with a known prefix.
pub fn token() -> String {
    format!("{}{}", "ghp_", "a8Kd03mZqP".repeat(4))
}

/// A made-up password of no known shape, and no word that marks an example.
pub fn password() -> String {
    ["v9#Lq2!x", "Rt7@pW4z", "Nb6$kY1m"].concat()
}

fn kinds(text: &str, path: &str) -> Vec<&'static str> {
    scan(text, path).iter().map(|h| h.kind).collect()
}

#[test]
fn hmac_is_that_of_rfc_4231() {
    let out = hmac(&[0x0b; 20], b"Hi There");
    let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    let value = password();
    assert_eq!(fingerprint(b"one", &value), fingerprint(b"one", &value));
    assert_ne!(fingerprint(b"one", &value), fingerprint(b"two", &value));
    assert_eq!(fingerprint(b"one", &value).len(), 16);
}

#[test]
fn each_shape_is_found_by_its_kind() {
    let (t, p) = (token(), password());
    let key = format!("-----BEGIN RSA {k}-----\n{}\n-----END RSA {k}-----\n", "MIIEvQIBADANBgkq".repeat(4), k = "PRIVATE KEY");
    for (kind, path, text) in [
        ("GitHub token", "a.py", format!("t = '{t}'")),
        ("AWS key id", "a.py", format!("AKIA{}", "Q7R2M9K4X1B8N3V6")),
        ("private key", "id", key),
        ("named value", "a.rs", format!("const DB_PASSWORD: &str = \"{p}\";")),
        ("named value", "a.json", format!("{{\"api_key\": \"{p}\"}}")),
        ("named value", ".env", format!("CLIENT_SECRET={p}\n")),
        ("auth header", "a.sh", format!("curl -H 'Authorization: Bearer {p}'")),
        ("URL password", "a.yml", format!("db: postgres://app:{}@db.local/x", "Zk3mQ9vT2x")),
    ] {
        assert!(kinds(&text, path).contains(&kind), "{kind} in {path}: {:?}", kinds(&text, path));
    }
    assert!(entropy(&p) >= ENTROPY_MIN && entropy("changemechangeme") < ENTROPY_MIN && entropy(&"x".repeat(20)) == 0.0);
}

#[test]
fn the_redaction_of_the_store_keeps_a_marker_and_still_takes_a_value() {
    let kept = "DB_PASSWORD = \"[secret: named value]\"\nGITHUB = '[secret: GitHub token]'";
    assert_eq!(redact_keeping_markers(kept), kept);
    let token = token();
    let out = redact_keeping_markers(&format!("[secret: {token}] and [secret: JWT]"));
    assert!(!out.contains(&token) && out.ends_with("[secret: JWT]"), "the value is still taken out");
}

#[test]
fn words_that_are_no_secret_are_not_found() {
    for (path, line) in [
        ("a.py", "password = \"changeme\""),
        ("a.py", "password = \"changemechangeme\""),
        ("a.py", "password = \"${VAR}\""),
        ("a.py", "api_key = \"<your-key>\""),
        ("a.py", "secret = \"xxxxxxxx\""),
        ("a.py", "token = \"xxxxxxxxxxxxxxxxxxxxxxxx\""),
        ("a.py", "token = \"/var/lib/app/token.json\""),
        ("a.py", "secret = \"./keys/2024/server.pem\""),
        ("a.py", "token = \"https://example.org/oauth2/v2/authorize\""),
        ("a.py", "token_url = \"abc123def456ghi789\""),
        ("a.py", "token = response.headers.get(name)"),
        ("a.sh", "curl https://example.org:8080/a@b"),
        (".env", "PASSWORD=$DATABASE_PASSWORD"),
        ("Cargo.lock", "token = \"9f86d081884c7d659a2feaa0c55ad015a3bf4f1b\""),
        ("pnpm-lock.yaml", "secret: sha512-9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"),
        ("a.md", "the header -----BEGIN RSA PRIVATE KEY----- starts such a file"),
    ] {
        assert_eq!(kinds(line, path), Vec::<&str>::new(), "{line}");
    }
    assert!(scan(&format!("key = AKIA{}", "IOSFODNN7EXAMPLE"), "a.py").iter().all(|h| h.example));
    assert!(!NO_SANDBOX.is_empty());
}
