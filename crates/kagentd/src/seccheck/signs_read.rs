//! One read of a server's two logs (security-checks.md section 19.2; security work): the constant script with the cursor's two numbers
//! over the one ssh runner, and the answer cut into its two rows by the run's token. The bytes are kept as bytes: the cursor counts them.

use super::server_rows::NOT_THERE;
use super::server_ssh::{signs_input, Gone, Ssh, ANSWER_MAX};
use super::signs_cursor::Cursor;

pub const NO_ANSWER: &str = "the server did not answer the read";
/// The status of a row the login has no right to read.
const NEEDS_RIGHTS: i32 = 77;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Untrusted: what the server printed.
    Said(Vec<u8>),
    NeedsRights,
    NotThere,
    /// Missing, cut or ended with a failure.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub logins: Row,
    pub web: Row,
}

fn find(in_it: &[u8], this: &[u8]) -> Option<usize> {
    in_it.windows(this.len()).position(|w| w == this)
}

/// A row between its two lines with the token; `None` when one of them is missing. The script's own `echo` after the row is not of it.
fn row(answer: &[u8], token: &str, id: &str) -> Option<Row> {
    let begin = format!("@{token} b {id}\n");
    let after = &answer[find(answer, begin.as_bytes())? + begin.len()..];
    let end = format!("\n@{token} e {id} ");
    let at = find(after, end.as_bytes())?;
    let status = &after[at + end.len()..];
    let status = std::str::from_utf8(&status[..status.iter().position(|b| *b == b'\n')?]).ok()?.parse::<i32>().ok()?;
    Some(match status {
        0 => Row::Said(after[..at].to_vec()),
        NEEDS_RIGHTS => Row::NeedsRights,
        NOT_THERE => Row::NotThere,
        _ => Row::Failed,
    })
}

/// One connection. An answer without either row is a failed read.
pub async fn read(ssh: &Ssh, alias: &str, cursor: &Cursor, now: u64) -> Result<Read, Gone> {
    let token = uuid::Uuid::new_v4().simple().to_string();
    let input = signs_input(&token, cursor.since(now), cursor.from())?;
    let answer = ssh.run(alias, input, ANSWER_MAX).await?;
    let (logins, web) = (row(&answer.out, &token, "auth"), row(&answer.out, &token, "access"));
    if logins.is_none() && web.is_none() {
        return Err(Gone::Failed(NO_ANSWER));
    }
    Ok(Read { logins: logins.unwrap_or(Row::Failed), web: web.unwrap_or(Row::Failed) })
}
