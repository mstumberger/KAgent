//! The exemptions of `secret_shape` never let through what the old rules masked or refused (import.md section 10.4.1, the security
//! review of the branch: M1 to M3, S1, S2). Every token is a fake made in the test; a failure names the case, never the text.

use super::redact::{fakes, secrets};
use crate::memory::find_secret;

/// M1: a known prefix wins over every placeholder shape, in the import and in the memory guard.
#[test]
fn a_known_prefix_always_wins_over_an_exemption() {
    for (k, t) in fakes().iter().enumerate() {
        for (w, wrapped) in [format!("{{{{{t}}}}}"), format!("${{{t}}}"), format!("<{t}>"), format!("[{t}]"), format!("{{{t}}}"), t.clone()].iter().enumerate() {
            let line = format!("token: {wrapped}");
            assert!(find_secret(&line).is_some(), "token {k} wrapper {w}: the guard refuses it");
            assert!(!secrets(&line).contains(t.as_str()), "token {k} wrapper {w}: the import masks it");
            assert!(!super::secret_shape::not_a_secret(wrapped), "token {k} wrapper {w}: no exemption");
        }
    }
}
