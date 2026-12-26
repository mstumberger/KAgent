//! The page's cache rule; moved from server.rs (`mod cache_tests`).

use super::door::page_cache_control;

#[test]
fn the_page_is_checked_on_every_load_and_hashed_files_are_kept() {
    assert_eq!(page_cache_control("/"), Some("no-cache"));
    assert_eq!(page_cache_control("/index.html"), Some("no-cache"));
    assert_eq!(page_cache_control("/settings/models"), Some("no-cache"));
    assert_eq!(page_cache_control("/assets/index-D9ITp-Ul.js"), Some("public, max-age=31536000, immutable"));
    for api in ["/api/state", "/ws", "/live"] {
        assert_eq!(page_cache_control(api), None, "{api}");
    }
}
