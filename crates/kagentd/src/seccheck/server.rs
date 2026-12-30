//! The server check (security-checks.md section 18; security work): the proof of a server. What the server answers is hostile data.

use super::checks::{self, Outcome, Report};
use super::server_ssh::{check_input, proof_input, Gone, Ssh, ANSWER_MAX, PROOF_MAX};
use super::server_judged::Judged;
use super::server_rows::Rows;
use super::{server_files, server_net, server_rows, server_state};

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

/// One check: one connection with the constant script, then the rules of that check over its rows.
pub async fn check(id: &str, alias: &str, ssh: &Ssh, now: i64) -> Report {
    let token = uuid::Uuid::new_v4().simple().to_string();
    let answer = match check_input(&token) {
        Ok(input) => ssh.run(alias, input, ANSWER_MAX).await,
        Err(gone) => Err(gone),
    };
    let answer = match answer {
        Ok(answer) => answer,
        Err(gone @ Gone::NotInstalled) => return Report::ended(Outcome::Skipped(gone.why().into())),
        Err(gone) => return Report::ended(Outcome::Failed(gone.why().into())),
    };
    let rows = server_rows::parse(&String::from_utf8_lossy(&answer.out), &token);
    let Some(judged) = judge(id, &rows, now) else { return Report::ended(Outcome::Failed("this check does not run on this target".into())) };
    judged.report(alias)
}

/// The rules of one check over the rows of an answer.
pub fn judge(id: &str, rows: &Rows, now: i64) -> Option<Judged> {
    Some(match id {
        checks::SERVER_LISTEN => server_net::listen(rows),
        checks::SERVER_SSH => server_net::sshd(rows),
        checks::SERVER_UPDATES => server_state::updates(rows, now),
        checks::SERVER_SERVICES => server_state::services(rows),
        checks::SERVER_FILES => server_files::files(rows),
        checks::SERVER_LOGS => server_files::logs(rows, now),
        _ => return None,
    })
}
