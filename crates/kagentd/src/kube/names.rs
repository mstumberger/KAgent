//! What a word from the owner's settings or from a model may look like before it can stand in an argument list (kubernetes.md section 5;
//! security work). Pure. Nothing here corrects a value: it is right or refused.

use crate::net::guard::clean;

/// No control or hidden character, not empty, never the start of an option.
fn plain(what: &str, v: &str) -> Result<(), String> {
    if v.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if v.chars().any(char::is_control) {
        return Err(format!("{what} holds a control character"));
    }
    if v.chars().any(kagent_core::safety::hidden_char) {
        return Err(format!("{what} holds a hidden character"));
    }
    if v.starts_with('-') {
        return Err(format!("{what} may not start with '-'"));
    }
    Ok(())
}

fn made_of(what: &str, v: &str, max: usize, dots: bool, rule: &str) -> Result<(), String> {
    plain(what, v)?;
    let edge = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let b = v.as_bytes();
    let ok = b.len() <= max && edge(b.first()) && edge(b.last()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || (dots && *c == b'.'));
    if ok { Ok(()) } else { Err(format!("{what} '{}' is not valid ({rule})", clean::line(v, 60))) }
}

/// An RFC 1123 label: a namespace, a container.
pub fn label(what: &str, v: &str) -> Result<(), String> {
    made_of(what, v, 63, false, "1 to 63 of a-z, 0-9 and '-', a letter or digit at both ends")
}

/// A DNS subdomain: the name of an object. It holds no `/`, so `TYPE/NAME` cannot be split.
pub fn object(what: &str, v: &str) -> Result<(), String> {
    made_of(what, v, 253, true, "1 to 253 of a-z, 0-9, '-' and '.', a letter or digit at both ends")
}

/// The owner's word for a cluster.
pub fn cluster(v: &str) -> Result<(), String> {
    made_of("the name", v, 40, false, "1 to 40 of a-z, 0-9 and '-', a letter or digit at both ends")
}

/// The name of a context inside a kubeconfig (EKS and GKE names hold `:`, `/`, `@` and `_`).
pub fn context(v: &str) -> Result<(), String> {
    plain("the context", v)?;
    if v.len() <= 253 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/@=+-".contains(&b)) {
        Ok(())
    } else {
        Err(format!("the context '{}' is not valid (1 to 253 of letters, digits and . _ : / @ = + -)", clean::line(v, 60)))
    }
}
