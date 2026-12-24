//! The checks of a path and of module parameters, and the hidden-character test of a root command (priv-ops.md; section 7 for the last).
//! Moved from ops.rs; the callers in ops.rs `run` call them in the same place, before acting.

use std::collections::BTreeMap;
use std::path::PathBuf;

use regex::Regex;

use super::{fail, re_param_key, re_param_val, Fail};
use crate::system::System;

/// A character that is invisible, moves the cursor, or changes the reading direction: a command holding one may run
/// something else than what was shown (priv-ops.md section 7). The same list as the daemon's `safety::hidden_char`.
pub fn hidden_char(c: char) -> bool {
    let u = c as u32;
    (c.is_control() && c != ' ')
        || matches!(u, 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180E | 0x3164 | 0xFEFF | 0xFFA0)
        || (0x200B..=0x200F).contains(&u)
        || (0x2028..=0x202E).contains(&u)
        || (0x2060..=0x206F).contains(&u)
        || (0xFFF0..=0xFFFB).contains(&u)
        || (0xE000..=0xF8FF).contains(&u)
        || (0xE0000..=0xE007F).contains(&u)
        || u >= 0xF0000
}

/// Lexical check: absolute, no `..`, `.` or empty components.
pub(super) fn clean_abs(path: &str) -> bool {
    path.starts_with('/') && !path.split('/').skip(1).any(|c| c.is_empty() || c == "." || c == "..")
}

/// A path may be used only if it matches the allowlist and nothing along the way is a
/// symlink that would redirect it (parent must canonicalize to itself; target itself
/// must not be a symlink).
pub(super) fn check_path(sys: &dyn System, path: &str, allow: &Regex) -> Result<PathBuf, Fail> {
    if !clean_abs(path) || !allow.is_match(path) {
        return fail("not_allowed", format!("path not in allowlist: {path}"));
    }
    let p = PathBuf::from(path);
    if let Some(parent) = p.parent() {
        if let Some(c) = sys.canonicalize(parent) {
            if c != parent {
                return fail("not_allowed", format!("symlink in path: {path}"));
            }
        }
    }
    if sys.is_symlink(&p) {
        return fail("not_allowed", format!("target is a symlink: {path}"));
    }
    Ok(p)
}

pub(super) fn params_ok(params: &BTreeMap<String, String>) -> Result<(), Fail> {
    for (k, v) in params {
        if !re_param_key().is_match(k) || !re_param_val().is_match(v) {
            return fail("invalid_input", format!("bad module parameter {k}={v}"));
        }
    }
    Ok(())
}
