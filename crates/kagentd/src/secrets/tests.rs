//! The token stores and what the redactor is told of them (token-guard.md section 3).

use super::*;

/// token-guard.md section 3: the token, a provider's key and a secret that passed through a store, whole and in part.
#[tokio::test]
async fn the_redactor_knows_the_token_the_provider_keys_and_the_stored_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let made = |a: &str| [a, "-made", "-up-", "for", "-this-test"].concat();
    let file = dir.path().join("providers.json");
    std::fs::write(&file, serde_json::json!({"providers": {"acme": {"id": "acme", "name": "Acme", "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:7992"}, "apiKey": made("provider")}}}).to_string()).unwrap();
    let store = Arc::new(ProviderStore::load(file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    assert_eq!(store.provider("acme").unwrap().api_key, made("provider"), "the fixture holds a key");
    let mask = redactor(made("token"), store);
    TokenStore::File(dir.path().join("x.secret")).set(&made("stored")).await.unwrap();
    assert_eq!(mask(&format!("a {} b", made("token"))), "a <redacted: KAgent API token> b");
    assert_eq!(mask(&made("provider")), "<redacted: the key of acme>");
    assert!(mask(&made("stored")).starts_with("<redacted: "));
    assert!(mask(&made("token")[3..14]).contains("<redacted: "), "a part of it");
    assert_eq!(mask("nothing of ours"), "nothing of ours");
    // What a local server is given for a key is a plain word, not a secret.
    for word in ["none", "ollama", "local", "1234567"] {
        let file = dir.path().join(format!("{word}.json"));
        std::fs::write(&file, serde_json::json!({"providers": {"acme": {"id": "acme", "name": "Acme", "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:7992"}, "apiKey": word}}}).to_string()).unwrap();
        let mask = redactor(made("token"), Arc::new(ProviderStore::load(file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap()));
        assert_eq!(mask(&format!("say {word} twice")), format!("say {word} twice"));
    }
}

#[tokio::test]
async fn the_token_file_round_trips_private_and_forgets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join(TELEGRAM_SECRET);
    let store = TokenStore::File(path.clone());
    assert_eq!(store.get().await.unwrap(), None, "nothing stored yet");
    store.clear().await.unwrap();

    store.set("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw").await.unwrap();
    assert_eq!(store.get().await.unwrap().as_deref(), Some("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "only the owner may read the token");
    assert!(!path.with_extension("tmp").exists(), "written whole, in one step");

    // What a hand edit leaves: whitespace around the token is not part of it, an empty file is no token.
    std::fs::write(&path, "  42:abc\n").unwrap();
    assert_eq!(store.get().await.unwrap().as_deref(), Some("42:abc"));
    std::fs::write(&path, "\n").unwrap();
    assert_eq!(store.get().await.unwrap(), None);

    store.set("42:abc").await.unwrap();
    store.clear().await.unwrap();
    assert!(!path.exists());
    assert_eq!(store.get().await.unwrap(), None);
    store.clear().await.unwrap();
}

#[tokio::test]
async fn a_keyring_that_does_not_answer_clears_nothing_when_the_caller_must_know() {
    async fn gone() -> Option<SecretService<'static>> {
        None
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mail-watch-w1.secret");
    std::fs::write(&file, "me\npw").unwrap();
    let store = TokenStore::KeyringOf { kind: "mail-watch", label: "l", id: "w1".into(), file: file.clone() };
    // The file is removed whatever the keyring says, and the caller is told that the keyring may still hold the secret: an older
    // one can be there beside the file. Who knows where it was kept decides (the mailbox watch's mark).
    let why = store.clear_in(gone, true).await.unwrap_err();
    assert!(!file.exists(), "no plain copy stays");
    assert_eq!(why.downcast_ref::<super::KeyringSilent>().map(|k| k.had_file), Some(true));
    // No file: the same answer, and it says so.
    let why = store.clear_in(gone, true).await.unwrap_err();
    assert_eq!(why.downcast_ref::<super::KeyringSilent>().map(|k| k.had_file), Some(false));
    let why = why.to_string();
    assert!(why.contains("does not answer") && why.contains("no password file was there") && !why.contains("pw"), "{why}");
    // The plain clear goes on as before: a token of a feature that is switched off must not block on a keyring that is gone.
    std::fs::write(&file, "me\npw").unwrap();
    store.clear_in(gone, false).await.unwrap();
    assert!(!file.exists());
}
