//! What may be stored of a text another program wrote (time-tracker.md section 11.1): the daemon's redaction, the secret scrub, a few
//! more shapes of a credential on a command line, and a cut. A URL loses everything but its host and path first.

use std::sync::OnceLock;

use regex::Regex;

use super::super::scope::clean_title;

fn patterns() -> &'static [(Regex, &'static str)] {
    static P: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    P.get_or_init(|| {
        [
            (r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{6,}", "$1 [removed]"),
            (r"(?i)(authorization:?\s*)\S+(\s+\S+)?", "$1[removed]"),
            (r"(?i)(--?(?:password|passwd|pwd|token|secret|api-?key|auth|pass)(?:=|\s+))\S+", "$1[removed]"),
            (r"(?i)\b([A-Z0-9_]*(?:PASSWORD|TOKEN|SECRET|API_?KEY)[A-Z0-9_]*=)\S+", "$1[removed]"),
            (r"://[^/\s:@]+:[^/\s@]+@", "://[removed]@"),
        ]
        .into_iter()
        .map(|(p, r)| (Regex::new(p).expect("a valid pattern"), r))
        .collect()
    })
}

/// `text` redacted, scrubbed and cut to `max` characters. Control characters go.
pub fn clean(text: &str, max: usize, redact: &(dyn Fn(&str) -> String + Sync)) -> String {
    let mut t = kagent_core::secrets::scrub(text);
    for (re, to) in patterns() {
        t = re.replace_all(&t, *to).into_owned();
    }
    clean_title(&t, max, redact)
}

/// A web address as `host/path`: no scheme, no user info, no query, no fragment; then cleaned.
pub fn clean_url(url: &str, max: usize, redact: &(dyn Fn(&str) -> String + Sync)) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let rest = rest.rsplit_once('@').filter(|(user, _)| !user.contains('/')).map_or(rest, |(_, r)| r);
    clean(rest.trim_end_matches('/'), max, redact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(t: &str) -> String {
        t.to_string()
    }

    #[test]
    fn a_token_on_a_command_line_is_never_kept() {
        let fake = "ghp_FAKEtoken0123456789abcdefABCDEF";
        for line in [
            format!("fetch-it -H \"Authorization: Bearer {fake}\" https://api.test/x"),
            format!("deploy --token {fake}"),
            format!("API_TOKEN={fake} ./run.sh"),
            format!("mysql --password=hunter2hunter2 -h db"),
            format!("git clone https://bob:{fake}@host.test/r.git"),
        ] {
            let out = clean(&line, 300, &same);
            assert!(!out.contains(fake) && !out.contains("hunter2"), "{line} -> {out}");
            assert!(out.contains("[removed]"), "{out}");
        }
        assert_eq!(clean("cargo test -p kagentd", 300, &same), "cargo test -p kagentd");
    }

    #[test]
    fn a_url_keeps_host_and_path_only() {
        let fake = "sk-FAKE0123456789abcdefghijkl";
        assert_eq!(clean_url(&format!("https://user:pw@docs.test/a/b/?token={fake}&x=1#frag"), 200, &same), "docs.test/a/b");
        assert_eq!(clean_url(&format!("https://docs.test/cb/{fake}"), 200, &same).contains(fake), false, "a key in the path is scrubbed");
        assert_eq!(clean_url("https://example.test/", 200, &same), "example.test");
    }

    #[test]
    fn a_text_is_cut_and_loses_control_characters() {
        let out = clean(&format!("a\u{7}b {}", "x".repeat(400)), 50, &same);
        assert!(out.chars().count() <= 50 && out.starts_with("ab "), "{out}");
    }
}
