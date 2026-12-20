//! Which daemon this is: the owner's (no `KAGENT_HOME`) or a second instance (a test, a trial run under `KAGENT_HOME`).
//! A second instance never reaches what belongs to the owner's daemon on the same desktop: it shows no tray icon (whose
//! menu has Quit), claims no KRunner name on the session bus, and its app window has a class of its own, so the window
//! manager scripts that hide, move or close "the KAgent window" find only its own window and never the owner's.

use std::sync::OnceLock;

/// The window class of the owner's daemon (KWin rules and the old daemons look for it).
pub const OWNER_CLASS: &str = "kagent-app";

/// A daemon started under `KAGENT_HOME` (`paths.rs`: tests use a temporary one).
pub fn second() -> bool {
    std::env::var_os("KAGENT_HOME").is_some()
}

/// The class of this daemon's app window (pure): the owner's, or one with this process's id.
pub fn class_for(second: bool, pid: u32) -> String {
    if second { format!("{OWNER_CLASS}-test-{pid}") } else { OWNER_CLASS.to_string() }
}

/// The class of this daemon's app window, fixed for its life. A test process has a test class too, KAGENT_HOME or not: the window code
/// looks the class up in the desktop's real client list, and the owner's open window must never be what a test finds (or acts on).
pub fn window_class() -> &'static str {
    static CLASS: OnceLock<String> = OnceLock::new();
    CLASS.get_or_init(|| class_for(second() || cfg!(test), std::process::id()))
}

/// Whether the tray icon is registered (pure): never for a second instance, never with `KAGENT_NO_TRAY`.
pub fn tray_wanted(second: bool, no_tray: bool) -> bool {
    !second && !no_tray
}

/// Whether the KRunner name (`org.kagent.KRunner`) is claimed on the session bus (pure): only by the owner's daemon on KDE.
/// A second instance that held it while the owner's daemon was down would answer the owner's Alt+Space.
pub fn krunner_wanted(second: bool, kde: bool) -> bool {
    !second && kde
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_has_a_window_class_of_its_own() {
        assert_eq!(class_for(false, 7), "kagent-app", "the owner's window keeps its class");
        let test = class_for(true, 4242);
        assert_ne!(test, OWNER_CLASS);
        assert!(test.contains("4242"), "{test}");
        // The lookup compares whole WM_CLASS strings: the test class never names the owner's window.
        assert!(!crate::tracker::x11::class_matches(b"kagent-app\0kagent-app\0", &test));
        assert!(crate::tracker::x11::class_matches(format!("{test}\0{test}\0").as_bytes(), &test));
        assert_ne!(class_for(true, 1), class_for(true, 2), "two test daemons do not share a window either");
    }

    #[test]
    fn a_second_instance_registers_no_tray_and_no_bus_name() {
        assert!(tray_wanted(false, false));
        assert!(!tray_wanted(false, true), "KAGENT_NO_TRAY");
        assert!(!tray_wanted(true, false), "a daemon under KAGENT_HOME has no tray (its menu has Quit)");
        assert!(krunner_wanted(false, true));
        assert!(!krunner_wanted(false, false), "not on another desktop");
        assert!(!krunner_wanted(true, true), "a daemon under KAGENT_HOME claims no session bus name");
    }

    /// A test process never has the owner's window class, with or without KAGENT_HOME: the window tests read the desktop's real client
    /// list, and an open KAgent window of the owner made them see "a window runs" (two `appwin::host_switch` tests failed while it was open).
    #[test]
    fn a_test_process_never_has_the_owners_window_class() {
        assert_ne!(window_class(), OWNER_CLASS);
        assert!(window_class().starts_with("kagent-app-test-"), "{}", window_class());
    }

    #[test]
    fn the_scripts_of_this_process_name_only_its_own_class() {
        // Every script of this process uses its own class (a test class: see the test above).
        let c = window_class();
        assert!(crate::appwin::kwin_close_script().contains(&format!("!== \"{c}\"")));
        assert!(crate::appwin::argv("/b", std::path::Path::new("/p"), "http://x", true, false).contains(&format!("--class={c}")));
    }
}
