//! The few commands KAgent speaks to a mail server (mail-watch.md section 3), a closed list: `CAPABILITY`, `LOGIN`, `EXAMINE`,
//! `UID SEARCH`, `UID FETCH` with `BODY.PEEK`, `IDLE` and `DONE`, `NOOP`; a connection ends by being closed. Nothing of a message is ever put into a command: the
//! values are the owner's (user, password, mailbox) and numbers. Nothing here changes the mailbox.

use std::time::Duration;

use chrono::{DateTime, FixedOffset};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::timeout;

use super::wire::Wire;

/// The sentence of a message that was deleted between the search and the fetch.
pub const GONE: &str = "the message is not there any more";

/// How long the server has for the answer to one command.
pub const ANSWER: Duration = Duration::from_secs(60);
/// The most answers one command is given before its own, and the most bytes of them in all beside the blocks the command allows.
pub const MAX_ANSWERS: usize = 4096;
/// How many numbers one search asks about (its answer is one line of at most 8 KiB), and how many such searches one look makes.
pub const SEARCH_STEP: u32 = 500;
pub const SEARCH_RANGES: usize = 64;
pub const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The server said no to the user name and password.
    Refused,
    /// Anything else: a fixed sentence, never a word of a message.
    Failed(String),
}

impl From<String> for Error {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl From<&str> for Error {
    fn from(why: &str) -> Self {
        Self::Failed(why.into())
    }
}

/// What the server says of the opened mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mailbox {
    pub uidvalidity: u32,
    pub uidnext: u32,
}

/// What a search in ranges found (`Client::new_from`).
#[derive(Debug, PartialEq, Eq)]
pub struct New {
    pub uids: Vec<u32>,
    /// The first number that was not looked at.
    pub next: u32,
    /// The newest message of the mailbox.
    pub top: u32,
}

/// What is known of a message before anything of it is fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub size: u64,
    /// When the server received it.
    pub arrived: DateTime<FixedOffset>,
}

/// One value of a `FETCH` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
}

/// One answer of the server: its line, and the blocks it announced with `{n}`, in order. In `text` a block stands as `{}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub blocks: Vec<Vec<u8>>,
}

/// Where a `{n}` that ends a line opens, and its number.
fn announced(line: &[u8]) -> Option<(usize, usize)> {
    let open = line.iter().rposition(|b| *b == b'{')?;
    let digits = line.get(open + 1..line.len().checked_sub(1)?)?;
    let ok = line.last() == Some(&b'}') && !digits.is_empty() && digits.len() <= 9 && digits.iter().all(u8::is_ascii_digit);
    ok.then(|| std::str::from_utf8(digits).ok()?.parse().ok()).flatten().map(|n| (open, n))
}

/// The pairs of a `FETCH` answer's list, `(NAME value NAME value)`: a number or a word, a quoted text, a block, or a list in brackets (kept
/// as its text). None: not such a list.
pub fn items(answer: &Answer) -> Option<Vec<(String, Value)>> {
    let text = answer.text.as_str();
    let list = text.get(text.find("FETCH (")? + 7..)?.strip_suffix(')')?;
    let (mut out, mut blocks, mut rest) = (Vec::new(), answer.blocks.iter(), list.trim_start());
    while !rest.is_empty() {
        let (name, after) = rest.split_once(' ')?;
        let after = after.trim_start();
        let (value, left) = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find('"')?;
            (Value::Text(quoted[..end].to_string()), &quoted[end + 1..])
        } else if let Some(left) = after.strip_prefix("{}") {
            (Value::Bytes(blocks.next()?.clone()), left)
        } else if after.starts_with('(') {
            let mut depth = 0usize;
            let end = after.char_indices().find_map(|(at, c)| {
                depth = match c {
                    '(' => depth + 1,
                    ')' => depth.checked_sub(1)?,
                    _ => depth,
                };
                (depth == 0).then_some(at)
            })?;
            (Value::Text(after[..=end].to_string()), &after[end + 1..])
        } else {
            let end = after.find(' ').unwrap_or(after.len());
            (Value::Text(after[..end].to_string()), &after[end..])
        };
        out.push((name.to_ascii_uppercase(), value));
        rest = left.trim_start();
    }
    Some(out)
}

fn text_of<'a>(all: &'a [(String, Value)], name: &str) -> Option<&'a str> {
    all.iter().find_map(|(n, v)| match v {
        Value::Text(t) if n == name => Some(t.as_str()),
        _ => None,
    })
}

pub struct Client<S> {
    wire: Wire<S>,
    tag: u32,
    /// The most bytes of a block the command in hand may be answered with.
    block_max: usize,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    /// Take the connection and the server's greeting.
    pub async fn greet(wire: Wire<S>) -> Result<Self, Error> {
        let mut client = Self { wire, tag: 0, block_max: 0 };
        let hello = timeout(ANSWER, client.answer()).await.map_err(|_| "the server did not greet")??;
        match hello.text.starts_with("* OK") {
            true => Ok(client),
            false => Err("the server did not greet as a mail server does".into()),
        }
    }

    /// One whole answer: a line, with every block it announces read up to what the command allows.
    async fn answer(&mut self) -> Result<Answer, Error> {
        let (mut text, mut blocks, mut held) = (String::new(), Vec::new(), 0usize);
        loop {
            let line = self.wire.line().await?;
            let Some((open, n)) = announced(&line) else {
                text.push_str(&String::from_utf8_lossy(&line));
                return Ok(Answer { text, blocks });
            };
            text.push_str(&String::from_utf8_lossy(&line[..open]));
            text.push_str("{}");
            // Counted before it is read: one answer with block after block fills no memory either.
            held += n;
            if n > self.block_max || text.len() > super::wire::MAX_LINE || held > MAX_ANSWER_BYTES + 2 * self.block_max {
                return Err("the server sent more than was asked for".into());
            }
            blocks.push(self.wire.block(n).await?);
        }
    }

    fn next_tag(&mut self) -> String {
        self.tag += 1;
        format!("K{:04}", self.tag)
    }

    /// Send one command and collect the answers up to its own. `NO` and `BAD` are errors with a fixed sentence.
    async fn run(&mut self, command: &str, block_max: usize) -> Result<Vec<Answer>, Error> {
        let tag = self.next_tag();
        self.block_max = block_max;
        self.wire.send(format!("{tag} {command}\r\n").as_bytes()).await?;
        timeout(ANSWER, self.until(&tag)).await.map_err(|_| "the server did not answer in time")?
    }

    async fn until(&mut self, tag: &str) -> Result<Vec<Answer>, Error> {
        let (mut all, mut bytes) = (Vec::new(), 0usize);
        loop {
            let answer = self.answer().await?;
            // A server that answers one command without end fills no memory: the answers of one command have a limit in all.
            bytes += answer.text.len() + answer.blocks.iter().map(Vec::len).sum::<usize>();
            if all.len() >= MAX_ANSWERS || bytes > MAX_ANSWER_BYTES + 2 * self.block_max {
                return Err("the server answered one command with too much".into());
            }
            if let Some(status) = answer.text.strip_prefix(tag).and_then(|rest| rest.strip_prefix(' ')) {
                return match status.starts_with("OK") {
                    true => Ok(all),
                    false => Err("the server refused a command".into()),
                };
            }
            if answer.text.starts_with("* BYE") {
                return Err("the server ended the connection".into());
            }
            all.push(answer);
        }
    }

    /// Wait for the server's "go on" after a `{n}` of ours.
    async fn go_on(&mut self) -> Result<(), Error> {
        let answer = timeout(ANSWER, self.answer()).await.map_err(|_| "the server did not answer in time")??;
        match answer.text.starts_with('+') {
            true => Ok(()),
            false => Err(Error::Refused),
        }
    }

    /// Log in. User and password go as counted blocks, so no character of them can be read as part of the command.
    pub async fn login(&mut self, user: &str, password: &str) -> Result<(), Error> {
        let tag = self.next_tag();
        self.block_max = 0;
        self.wire.send(format!("{tag} LOGIN {{{}}}\r\n", user.len()).as_bytes()).await?;
        self.go_on().await.map_err(|_| Error::Failed("the server does not take a login in this form".into()))?;
        self.wire.send(format!("{user} {{{}}}\r\n", password.len()).as_bytes()).await?;
        self.go_on().await.map_err(|_| Error::Failed("the server does not take a login in this form".into()))?;
        self.wire.send(format!("{password}\r\n").as_bytes()).await?;
        match timeout(ANSWER, self.until(&tag)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(Error::Failed(why))) if why == "the server refused a command" => Err(Error::Refused),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the server did not answer in time".into()),
        }
    }

    /// Whether the server can tell of new mail by itself.
    pub async fn can_idle(&mut self) -> Result<bool, Error> {
        let all = self.run("CAPABILITY", 0).await?;
        Ok(all.iter().filter(|a| a.text.starts_with("* CAPABILITY")).any(|a| a.text.split(' ').any(|word| word.eq_ignore_ascii_case("IDLE"))))
    }

    /// Open the mailbox read-only. Its name is the owner's, of plain characters (`Watch::check`).
    pub async fn examine(&mut self, mailbox: &str) -> Result<Mailbox, Error> {
        let quoted = mailbox.replace('\\', "\\\\").replace('"', "\\\"");
        let all = self.run(&format!("EXAMINE \"{quoted}\""), 0).await?;
        let number = |name: &str| all.iter().find_map(|a| a.text.split_once(&format!("[{name} "))?.1.split(']').next()?.parse::<u32>().ok());
        match (number("UIDVALIDITY"), number("UIDNEXT")) {
            (Some(uidvalidity), Some(uidnext)) => Ok(Mailbox { uidvalidity, uidnext }),
            _ => Err("the server did not say which message comes next".into()),
        }
    }

    /// The numbers of the messages in `set`, lowest first. The answer is one line with a limit, so a set names few numbers.
    async fn search(&mut self, set: &str) -> Result<Vec<u32>, Error> {
        let all = self.run(&format!("UID SEARCH UID {set}"), 0).await?;
        let mut found: Vec<u32> = all.iter().filter_map(|a| a.text.strip_prefix("* SEARCH")).flat_map(|rest| rest.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>()).collect();
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// The newest message at or after `from`; for a `from` just below the next number, which is how Check asks.
    pub async fn search_from(&mut self, from: u32) -> Result<Vec<u32>, Error> {
        Ok(self.search(&format!("{from}:*")).await?.into_iter().filter(|n| *n >= from).collect())
    }

    /// The new messages from `from` on, lowest first, asked in ranges of `SEARCH_STEP` numbers: after a long time off a mailbox
    /// has more new messages than one answer line holds, and the watch must still go on. It stops once more than `most` were
    /// found or after `SEARCH_RANGES` ranges; `next` is the first number that was not looked at, `top` the newest message.
    pub async fn new_from(&mut self, from: u32, most: usize) -> Result<New, Error> {
        let Some(top) = self.search("*").await?.into_iter().max().filter(|top| *top >= from) else { return Ok(New { uids: Vec::new(), next: from, top: from.saturating_sub(1) }) };
        let (mut uids, mut next) = (Vec::new(), from);
        for _ in 0..SEARCH_RANGES {
            let last = next.saturating_add(SEARCH_STEP - 1).min(top);
            uids.extend(self.search(&format!("{next}:{last}")).await?.into_iter().filter(|n| (next..=last).contains(n)));
            next = last.saturating_add(1);
            if last >= top || uids.len() > most {
                break;
            }
        }
        Ok(New { uids, next, top })
    }

    /// The `FETCH` answer about message `uid`; answers about other messages (a flag someone else changed) are passed over.
    async fn fetch(&mut self, uid: u32, what: &str, block_max: usize) -> Result<Vec<(String, Value)>, Error> {
        let all = self.run(&format!("UID FETCH {uid} ({what})"), block_max).await?;
        all.iter().filter_map(items).find(|i| text_of(i, "UID") == Some(uid.to_string().as_str())).ok_or_else(|| GONE.into())
    }

    pub async fn meta(&mut self, uid: u32) -> Result<Meta, Error> {
        let all = self.fetch(uid, "UID RFC822.SIZE INTERNALDATE", 0).await?;
        let size = text_of(&all, "RFC822.SIZE").and_then(|s| s.parse().ok());
        let arrived = text_of(&all, "INTERNALDATE").and_then(|d| DateTime::parse_from_str(d.trim(), "%d-%b-%Y %H:%M:%S %z").ok());
        match (size, arrived) {
            (Some(size), Some(arrived)) => Ok(Meta { size, arrived }),
            _ => Err("the server did not say how large or how old the message is".into()),
        }
    }

    /// The header block of a message, at most `max` bytes of it asked for; `None`: it is longer. The message stays unread on the server.
    pub async fn header(&mut self, uid: u32, max: usize) -> Result<Option<Vec<u8>>, Error> {
        let all = self.fetch(uid, &format!("UID BODY.PEEK[HEADER]<0.{}>", max + 1), max + 1).await?;
        let block = all.into_iter().find_map(|(name, value)| match value {
            Value::Bytes(b) if name.starts_with("BODY[HEADER]") => Some(b),
            _ => None,
        });
        match block {
            Some(b) if b.len() > max => Ok(None),
            Some(b) => Ok(Some(b)),
            None => Err("the server did not send the headers".into()),
        }
    }

    /// A whole message, at most `max` bytes of it asked for; `None`: it is longer. The message stays unread on the server.
    pub async fn whole(&mut self, uid: u32, max: usize) -> Result<Option<Vec<u8>>, Error> {
        let all = self.fetch(uid, &format!("UID BODY.PEEK[]<0.{}>", max + 1), max + 1).await?;
        let block = all.into_iter().find_map(|(name, value)| match value {
            Value::Bytes(b) if name.starts_with("BODY[]") => Some(b),
            _ => None,
        });
        match block {
            Some(b) if b.len() > max => Ok(None),
            Some(b) => Ok(Some(b)),
            None => Err("the server did not send the message".into()),
        }
    }

    /// Wait until the server tells of a new message, or `most` has passed; true: it told. Then leave the waiting in either case.
    pub async fn idle(&mut self, most: Duration) -> Result<bool, Error> {
        let tag = self.next_tag();
        self.block_max = 0;
        self.wire.send(format!("{tag} IDLE\r\n").as_bytes()).await?;
        self.go_on().await.map_err(|_| Error::Failed("the server did not start waiting".into()))?;
        let told = timeout(most, async {
            loop {
                let answer = self.answer().await?;
                if answer.text.starts_with("* BYE") {
                    return Err(Error::Failed("the server ended the connection".into()));
                }
                if answer.text.starts_with("* ") && answer.text.ends_with(" EXISTS") {
                    return Ok(());
                }
            }
        })
        .await;
        let told = match told {
            Ok(Ok(())) => true,
            Ok(Err(e)) => return Err(e),
            Err(_) => false,
        };
        self.wire.send(b"DONE\r\n").await?;
        timeout(ANSWER, self.until(&tag)).await.map_err(|_| "the server did not answer in time")??;
        Ok(told)
    }

    /// Ask nothing: the server answers, so the connection is known to live.
    pub async fn noop(&mut self) -> Result<(), Error> {
        self.run("NOOP", 0).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str, blocks: &[&[u8]]) -> Answer {
        Answer { text: text.into(), blocks: blocks.iter().map(|b| b.to_vec()).collect() }
    }

    #[test]
    fn a_block_is_announced_only_at_the_end_of_a_line() {
        assert_eq!(announced(b"* 1 FETCH (BODY[HEADER]<0> {312}"), Some((27, 312)));
        assert_eq!(announced(b"x {007}"), Some((2, 7)));
        for not in [&b"* 1 FETCH (UID 4)"[..], b"{12} more", b"{}", b"{-1}", b"{1x}", b"{99999999999}", b"}"] {
            assert_eq!(announced(not), None, "{}", String::from_utf8_lossy(not));
        }
    }

    #[test]
    fn the_items_of_a_fetch_answer_in_any_order() {
        let a = answer("* 7 FETCH (FLAGS (\\Seen \\Answered) INTERNALDATE \"17-Jul-2026 02:44:25 +0200\" UID 41 RFC822.SIZE 2048 BODY[HEADER]<0> {})", &[b"From: a@b.example\r\n\r\n"]);
        let all = items(&a).unwrap();
        assert_eq!(text_of(&all, "UID"), Some("41"));
        assert_eq!(text_of(&all, "RFC822.SIZE"), Some("2048"));
        assert_eq!(text_of(&all, "FLAGS"), Some("(\\Seen \\Answered)"));
        assert_eq!(text_of(&all, "INTERNALDATE"), Some("17-Jul-2026 02:44:25 +0200"));
        assert_eq!(all.last().unwrap().1, Value::Bytes(b"From: a@b.example\r\n\r\n".to_vec()));
    }

    #[test]
    fn what_is_not_a_fetch_list_gives_nothing() {
        for bad in ["* 7 EXISTS", "* 7 FETCH (UID 41", "* 7 FETCH (UID)", "* 7 FETCH (FLAGS (\\Seen UID 41)", "* 7 FETCH (BODY[HEADER] {})"] {
            assert_eq!(items(&answer(bad, &[])), None, "{bad}");
        }
    }
}
