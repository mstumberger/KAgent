//! The class of a requested path (security-checks.md section 19.3): the one place a path is looked at. The paths a site must not serve
//! are the site check's own table (section 17.5); this file adds a short list of probes and the ends of login paths.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

use super::signs_decoys::Decoys;
use super::signs_event::PathClass;
use super::site_files::FILES;

/// Admin and configuration paths that are asked for by those who look around. `.git/` anywhere counts too.
pub const PROBES: [&str; 20] = [
    "/admin", "/administrator", "/wp-admin", "/phpmyadmin", "/pma", "/.env.local", "/.env.production", "/.env.bak", "/config.json", "/config.php",
    "/wp-config.php", "/xmlrpc.php", "/eval-stdin.php", "/boaform/admin/formlogin", "/manager/html", "/solr/admin", "/hnap1", "/console",
    "/.ssh/id_rsa", "/.vscode/sftp.json",
];
pub const LOGIN_ENDS: [&str; 11] =
    ["/login", "/log-in", "/signin", "/sign-in", "/sign_in", "/wp-login.php", "/login.php", "/auth", "/session", "/sessions", "/token"];

/// The keys of the two hashes: made at the daemon's start and held in memory only.
#[derive(Default, Clone)]
pub struct Keys(RandomState);

impl Keys {
    pub fn hash(&self, of: &str) -> u64 {
        self.0.hash_one(of)
    }
}

/// Apache's sort links of a folder listing: `?C=M;O=A`.
fn sorts_a_listing(query: &str) -> bool {
    let mut parts = query.split([';', '&']);
    matches!(parts.next(), Some("C=N" | "C=M" | "C=S" | "C=D")) && matches!(parts.next(), Some("O=A" | "O=D"))
}

/// The class of a request target and the status it was answered with. The path and the query are not kept. A page view of an address that
/// ends in `/` is no folder listing: that takes a listing's sort query, or a folder other than `/` that was refused or is not there.
pub fn class(target: &str, status: u16, keys: &Keys, decoys: &Decoys) -> PathClass {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // Before every other class, and on the path as it was written (section 19.8 Y4).
    if decoys.matches(path) {
        return PathClass::Decoy;
    }
    let lower = path.to_ascii_lowercase();
    let end = lower.trim_end_matches('/');
    if lower.contains("/.git/") || FILES.iter().any(|f| end.ends_with(&f.path.to_ascii_lowercase())) || PROBES.iter().any(|p| end.ends_with(p)) {
        return PathClass::Sensitive;
    }
    if LOGIN_ENDS.iter().any(|p| end.ends_with(p)) {
        return PathClass::Login;
    }
    if let Some((under, last)) = path.trim_end_matches('/').rsplit_once('/') {
        if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(number) = last.parse() {
                return PathClass::Numbered { number, under: keys.hash(under) };
            }
        }
    }
    if sorts_a_listing(query) || (path != "/" && path.ends_with('/') && matches!(status, 403 | 404)) {
        return PathClass::Listing;
    }
    PathClass::Other
}
