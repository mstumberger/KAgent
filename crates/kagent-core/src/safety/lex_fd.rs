//! The file descriptor before a redirect (`2>`, and bash's named form `{fd}>`): part of the redirect, never the program of the command
//! (security review 1 of #309: `{fd}>/dev/null apt install x` was read as the program `{fd}`).

/// `2` in `2>`.
pub(super) fn fd_number(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// `{fd}` in `{fd}>`: a variable name in braces.
pub(super) fn fd_name(t: &str) -> bool {
    let Some(name) = t.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else { return false };
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
