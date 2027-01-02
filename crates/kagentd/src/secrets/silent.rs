//! The answer of a clear that must know, when no keyring answers.

/// `clear_surely` when no keyring answers: the file that stands in for the keyring is gone (`had_file`: one was there), and the
/// secret may still be in the keyring. Every other error of a clear is a failure (a delete the keyring refused, a file that could
/// not be removed).
#[derive(Debug)]
pub struct KeyringSilent {
    pub kind: String,
    pub had_file: bool,
}

impl std::fmt::Display for KeyringSilent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let file = if self.had_file { "its password file was removed" } else { "no password file was there" };
        write!(f, "the keyring does not answer: the {} secret may still be in it ({file})", self.kind)
    }
}

impl std::error::Error for KeyringSilent {}
