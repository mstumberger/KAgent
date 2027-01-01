//! One read of a server's two logs (security-checks.md section 19.2; security work): the constant script with the cursor's two numbers
//! over the one ssh runner, and the answer cut into its two rows by the run's token. The bytes are kept as bytes: the cursor counts them.

use super::server_rows::NOT_THERE;
use super::server_ssh::{signs_input, Gone, Ssh, ANSWER_MAX};
use super::signs_cursor::{Cursor, ACCESS_CAP, AUTH_CAP, FAR};

pub const NO_ANSWER: &str = "the server did not answer the read";
pub const NO_CLOCK: &str = "the server did not say what time it is";
/// The status of a row the login has no right to read.
const NEEDS_RIGHTS: i32 = 77;
/// The status of a web log that is not a regular file.
const NOT_A_FILE: i32 = 66;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Untrusted: what the server printed.
    Said(Vec<u8>),
    NeedsRights,
    NotThere,
    NotAFile,
    /// Missing, cut or ended with a failure.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The server's time in seconds, after the reads.
    pub clock: u64,
    pub logins: Row,
    pub web: Row,
}

fn find(in_it: &[u8], this: &[u8]) -> Option<usize> {
    in_it.windows(this.len()).position(|w| w == this)
}

/// What a read printed, when its own status line says it went well or it filled the cap. `head` cuts the status line off a read that is
/// over the cap. `skip`: bytes before the read that are no part of it.
fn read_of(content: &[u8], token: &str, id: &str, skip: usize, cap: usize) -> Row {
    let marker = format!("\n@{token} r {id} ");
    let said = content.windows(marker.len()).rposition(|w| w == marker.as_bytes());
    let data = &content[..said.unwrap_or(content.len())];
    let full = data.len() >= skip + cap;
    let went = said.is_some_and(|p| content[p + marker.len()..].split(|b| *b == b'\n').next() == Some(b"0".as_slice()));
    if !full && !went {
        return Row::Failed;
    }
    Row::Said(data[..data.len().min(skip + cap)].to_vec())
}

/// The status and the output of a row between its two lines with the token; `None` when one of them is missing. The script's own `echo`
/// after the row is not of it.
fn block<'a>(answer: &'a [u8], token: &str, id: &str) -> Option<(i32, &'a [u8])> {
    let begin = format!("@{token} b {id}\n");
    let after = &answer[find(answer, begin.as_bytes())? + begin.len()..];
    let end = format!("\n@{token} e {id} ");
    let at = find(after, end.as_bytes())?;
    let status = &after[at + end.len()..];
    let status = std::str::from_utf8(&status[..status.iter().position(|b| *b == b'\n')?]).ok()?.parse::<i32>().ok()?;
    Some((status, &after[..at]))
}

fn row(answer: &[u8], token: &str, id: &str) -> Option<Row> {
    let (status, content) = block(answer, token, id)?;
    Some(match status {
        // The web log's size line is printed before the read itself.
        0 if id == "access" => read_of(content, token, id, content.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1), ACCESS_CAP),
        0 => read_of(content, token, id, 0, AUTH_CAP),
        NEEDS_RIGHTS => Row::NeedsRights,
        NOT_THERE => Row::NotThere,
        NOT_A_FILE => Row::NotAFile,
        _ => Row::Failed,
    })
}

/// One connection. An answer without either row is a failed read.
pub async fn read(ssh: &Ssh, alias: &str, cursor: &Cursor, now: u64) -> Result<Read, Gone> {
    let token = uuid::Uuid::new_v4().simple().to_string();
    let input = signs_input(&token, cursor.since(now), cursor.from())?;
    let answer = ssh.run(alias, input, ANSWER_MAX).await?;
    rows(&answer.out, &token)
}

/// The two rows of an answer.
pub fn rows(answer: &[u8], token: &str) -> Result<Read, Gone> {
    let (logins, web) = (row(answer, token, "auth"), row(answer, token, "access"));
    if logins.is_none() && web.is_none() {
        return Err(Gone::Failed(NO_ANSWER));
    }
    let clock = block(answer, token, "clock").filter(|c| c.0 == 0).and_then(|c| std::str::from_utf8(c.1).ok()?.trim().parse::<u64>().ok());
    let Some(clock) = clock.filter(|c| *c <= FAR) else { return Err(Gone::Failed(NO_CLOCK)) };
    Ok(Read { clock, logins: logins.unwrap_or(Row::Failed), web: web.unwrap_or(Row::Failed) })
}
