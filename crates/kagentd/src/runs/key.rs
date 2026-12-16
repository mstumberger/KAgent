//! The key that signs the pins of the runs (workflows.md section 28.5): 32 random bytes in `<config>/runs.secret` (0600), made at the first
//! start and then kept. The file is a credential file (token-guard.md): no tool of the agent reads it and none writes it, so a run file that a
//! tool changed cannot carry a matching signature.

use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rand::RngCore;

/// The key at `path`; made when the file is not there. A file that is there and cannot be read, or is empty, is an error: a new key
/// would make every signed run unusable without the owner knowing why.
pub fn load_or_create(path: &Path) -> std::io::Result<Vec<u8>> {
    match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
        Ok(mut f) => {
            let mut bytes = [0u8; 32];
            rand::rng().fill_bytes(&mut bytes);
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            writeln!(f, "{hex}")?;
            f.sync_all()?;
            Ok(hex.into_bytes())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let mut text = String::new();
            std::fs::File::open(path)?.read_to_string(&mut text)?;
            let key = text.trim();
            if key.len() < 32 {
                return Err(std::io::Error::other(format!("{} is too short to be the key of the runs", path.display())));
            }
            Ok(key.as_bytes().to_vec())
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_made_once_kept_private_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.secret");
        let a = load_or_create(&path).unwrap();
        assert!(a.len() >= 32);
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(load_or_create(&path).unwrap(), a, "the same key the next time");
        std::fs::write(&path, "short").unwrap();
        assert!(load_or_create(&path).is_err(), "a damaged file is not replaced by a new key");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "short");
    }
}
