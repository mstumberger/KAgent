//! The connection of Home Assistant (home-assistant.md sections 2 and 3): the token kept with its origin, never in a view.

use std::sync::{Arc, OnceLock, RwLock};

use super::*;
use crate::settings::Settings;

pub const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.SECRET-HOME-TOKEN-0123456789.sig";

/// A `Home` over settings of its own and a token file in `dir`.
pub fn home_in(dir: &std::path::Path, url: &str, enabled: bool) -> (Arc<Home>, Arc<RwLock<Settings>>) {
    let mut s = Settings::defaults();
    if !url.is_empty() {
        s.patch(json!({"home": {"url": url, "enabled": enabled}})).unwrap();
    }
    let s = Arc::new(RwLock::new(s));
    let cell: SettingsCell = Arc::new(OnceLock::new());
    let _ = cell.set(s.clone());
    (Home::new(cell, TokenStore::File(dir.join("home-assistant.secret"))), s)
}

#[tokio::test]
async fn the_token_is_kept_with_its_origin_and_no_view_holds_it() {
    let dir = tempfile::tempdir().unwrap();
    let (home, settings) = home_in(dir.path(), "", false);
    assert!(home.set_token(TOKEN).await.unwrap_err().contains("set the Home Assistant address first"));
    assert!(!dir.path().join("home-assistant.secret").exists(), "nothing stored without an address");

    settings.write().unwrap().patch(json!({"home": {"url": "http://homeassistant.local:8123"}})).unwrap();
    home.set_token(&format!("  {TOKEN}\n")).await.unwrap();
    let file = dir.path().join("home-assistant.secret");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("http://homeassistant.local:8123\n{TOKEN}"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(home.token().await.as_deref(), Some(TOKEN));
    let view = home.view().await;
    assert_eq!(view["hasToken"], true);
    assert!(!view.to_string().contains("SECRET-HOME-TOKEN"), "{view}");

    // Another origin finds no token: nothing would be sent there.
    settings.write().unwrap().patch(json!({"home": {"url": "https://ha.example.org"}})).unwrap();
    assert_eq!(home.token().await, None);
    let view = home.view().await;
    assert_eq!((view["hasToken"].as_bool(), view["tokenFor"].as_str()), (Some(false), Some("http://homeassistant.local:8123")));

    // A new daemon reads it back from the file.
    let (again, s2) = home_in(dir.path(), "http://homeassistant.local:8123", false);
    assert_eq!(again.token().await.as_deref(), Some(TOKEN));
    drop(s2);
    again.clear_token().await.unwrap();
    assert!(!file.exists() && again.token().await.is_none());
}

#[test]
fn a_token_is_one_line_without_spaces() {
    assert_eq!(check_token(" abc.def "), Ok("abc.def"));
    for bad in ["", "  ", "two words", "a\nb", "é", &"x".repeat(TOKEN_MAX + 1)] {
        assert!(check_token(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_section_is_protected_and_the_token_file_is_a_credential() {
    for key in ["home", "home.enabled", "home.url", "home.maxEntities"] {
        assert!(crate::settings_tool::keys::is_protected(key), "{key}");
    }
    let guard = include_str!("../../../kagent-core/src/agent/hooks/protect.rs");
    assert!(guard.contains("home-assistant.secret"), "the token guard lists the token file");
    assert_eq!(crate::secrets::HOME_ASSISTANT.file, "home-assistant.secret");
}
