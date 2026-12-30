//! The server check (security-checks.md section 18; security work): the proof of a server. What the server answers is hostile data.

use super::server_ssh::{proof_input, Gone, Ssh, PROOF_MAX};

pub const NO_MATCH: &str = "~/.kagent-check on the server does not match this target's line (or is not there)";

/// Whether the two are the same, in a time that depends on the length of `expected` only.
pub fn same(found: &[u8], expected: &[u8]) -> bool {
    let differ = expected.iter().enumerate().fold(found.len() ^ expected.len(), |d, (i, e)| d | usize::from(e ^ found.get(i).copied().unwrap_or(0)));
    std::hint::black_box(differ) == 0
}

/// One connection that reads at most 200 bytes of the proof file and compares them. Nothing of them goes anywhere.
pub async fn prove(ssh: &Ssh, alias: &str, token: &str) -> Result<(), Gone> {
    let answer = match ssh.run(alias, proof_input(), PROOF_MAX).await {
        // More than the script can ask for is not the file.
        Err(Gone::TooBig) => return Err(Gone::Failed(NO_MATCH)),
        answer => answer?,
    };
    let expected = format!("kagent-check={token}");
    if answer.status != 0 || token.is_empty() || !same(answer.out.trim_ascii(), expected.as_bytes()) {
        return Err(Gone::Failed(NO_MATCH));
    }
    Ok(())
}
