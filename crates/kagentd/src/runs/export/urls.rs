//! Secrets inside addresses (workflows.md section 33.4, security work): `secrets::scrub` leaves a word that is an address as it is.

use std::sync::OnceLock;

use kagent_core::secrets::REMOVED;
use regex::{Captures, Regex};

use super::forms::{self, Named};

fn pattern(at: &'static OnceLock<Regex>, source: &str) -> &'static Regex {
    at.get_or_init(|| Regex::new(source).expect("a valid pattern"))
}

/// `text` without the secrets of its addresses.
pub fn without(text: &str) -> String {
    static HOOKS: OnceLock<Regex> = OnceLock::new();
    static BOT: OnceLock<Regex> = OnceLock::new();
    static USER: OnceLock<Regex> = OnceLock::new();
    static PORT: OnceLock<Regex> = OnceLock::new();
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    static TELEGRAM: OnceLock<Regex> = OnceLock::new();
    static PARAMETER: OnceLock<Regex> = OnceLock::new();
    // A `/` as JSON may write it: `\/`.
    let hooks = pattern(&HOOKS, r#"(?:https?:(?:\\?/){2})?(?:hooks\.slack\.com\\?/services|(?:ptb\.|canary\.)?discord(?:app)?\.com\\?/api(?:\\?/v\d+)?\\?/webhooks)\\?/[^\s"'<>]+"#);
    let out = hooks.replace_all(text, REMOVED);
    let telegram = pattern(&TELEGRAM, r#"(api\.telegram\.org\\?/(?:file\\?/)?)bot[^/\\\s"'<>]+"#);
    let out = telegram.replace_all(&out, |c: &Captures| format!("{}{REMOVED}", &c[1]));
    let out = pattern(&BOT, r"bot\d{5,}:[A-Za-z0-9_-]{20,}").replace_all(&out, REMOVED);
    // A signature or a code in an address that is not written whole: a relative one, or with `\/`.
    let parameter = pattern(&PARAMETER, r#"(?i)([?&](?:sig|signature|x-amz-signature|token|access_token|code)=)[^&#\s"'<>\\]+"#);
    let out = parameter.replace_all(&out, |c: &Captures| format!("{}{REMOVED}", &c[1]));
    // `user:password@`, the password with a `/` of its own too; a number after the `:` and before a `/` is a port.
    let port = pattern(&PORT, r"^\d+(?:[/?#]|$)");
    let user = pattern(&USER, r#"([A-Za-z][A-Za-z0-9+.-]*://)[^/\s"'<>:@\[]*:([^\s"'<>]*)@"#);
    let out = user.replace_all(&out, |c: &Captures| if port.is_match(&c[2]) { c[0].to_string() } else { format!("{}{REMOVED}@", &c[1]) });
    let address = pattern(&ADDRESS, r#"([A-Za-z][A-Za-z0-9+.-]*://[^\s"'<>`\\/?#]*)([^\s"'<>`\\]+)"#);
    address.replace_all(&out, |c: &Captures| format!("{}{}", &c[1], rest(&c[2]))).into_owned()
}

/// The path, the query and the fragment of an address, part by part.
fn rest(rest: &str) -> String {
    let mut out = String::with_capacity(rest.len());
    let mut before = "";
    for piece in rest.split_inclusive(['/', '?', '&', '#', ';']) {
        let part = piece.trim_end_matches(['/', '?', '&', '#', ';']);
        match part.split_once('=') {
            Some((name, value)) if !value.is_empty() && (secret_parameter(name) || key_like(value, before)) => {
                out.push_str(name);
                out.push('=');
                out.push_str(REMOVED);
            }
            _ if key_like(part, before) => out.push_str(REMOVED),
            _ => out.push_str(part),
        }
        out.push_str(&piece[part.len()..]);
        before = part;
    }
    out
}

fn secret_parameter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let known = ["sig", "signature", "code", "key", "auth", "jwt", "sas", "pass", "session", "sessionid", "x-amz-signature", "x-amz-credential"];
    known.contains(&name.as_str()) || forms::named(&name) != Named::Plain
}

/// A run of 32 letters and digits, or a long word of letters of both cases and digits. A commit id stays where an address names one.
fn key_like(part: &str, before: &str) -> bool {
    static RUN: OnceLock<Regex> = OnceLock::new();
    static MIXED: OnceLock<Regex> = OnceLock::new();
    let commit = matches!(before, "commit" | "commits" | "tree" | "blob" | "compare") && part.len() == 40 && part.bytes().all(|b| b.is_ascii_hexdigit());
    if commit {
        return false;
    }
    let mixed = pattern(&MIXED, r"^[A-Za-z0-9_+=-]{32,}$").is_match(part)
        && [|c: char| c.is_ascii_uppercase(), |c: char| c.is_ascii_lowercase(), |c: char| c.is_ascii_digit()].iter().all(|is| part.chars().any(is));
    mixed || pattern(&RUN, r"[A-Za-z0-9+=]{32,}").is_match(part)
}
