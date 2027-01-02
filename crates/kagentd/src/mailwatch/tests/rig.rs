//! The mail server of the tests: it speaks the few commands KAgent sends, keeps every command it got, and answers from a mailbox the
//! test fills. It refuses anything that would change a mailbox, so a test that sees such a command in the record fails on it.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use super::{FRIEND, PASSWORD, SERVER};

pub struct Mail {
    pub uid: u32,
    pub size: u64,
    /// As the server writes it: `01-Jan-2027 11:00:00 +0100`.
    pub arrived: String,
    pub headers: Vec<u8>,
    /// What follows the headers.
    pub body: Vec<u8>,
}

#[derive(Default)]
pub struct Rig {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub mails: Vec<Mail>,
    pub idle: bool,
    /// Send a header block longer than the client asked for.
    pub oversend: bool,
    /// Every command line as received, without the password.
    pub commands: Vec<String>,
    pub logins: u32,
}

pub type Shared = Arc<Mutex<Rig>>;

pub fn rig() -> Shared {
    Arc::new(Mutex::new(Rig { uidvalidity: 7, uidnext: 10, idle: true, ..Rig::default() }))
}

/// The headers of a message of `from` that the owner's server calls proven.
pub fn proven(from: &str) -> Vec<u8> {
    let domain = from.rsplit_once('@').unwrap().1;
    format!("Authentication-Results: {SERVER};\r\n\tdkim=pass header.d={domain};\r\n\tdmarc=pass (p=REJECT) header.from={domain}\r\nFrom: Billing <{from}>\r\nSubject: SECRET SUBJECT of the invoice\r\nDate: Fri, 01 Jan 2027 10:00:00 +0100\r\n\r\n").into_bytes()
}

pub fn mail(uid: u32, headers: Vec<u8>) -> Mail {
    Mail { uid, size: 2048, arrived: "01-Jan-2027 11:00:00 +0100".into(), headers, body: b"Please pay invoice 12 by Friday.\r\n".to_vec() }
}

pub fn friend(uid: u32) -> Mail {
    mail(uid, proven(FRIEND))
}

/// Add a message as the server does: it gets the next number.
pub fn deliver(rig: &Shared, make: impl FnOnce(u32) -> Mail) -> u32 {
    let mut rig = rig.lock().unwrap();
    let uid = rig.uidnext;
    rig.mails.push(make(uid));
    rig.uidnext += 1;
    uid
}

/// The commands that were received, without their tags.
pub fn commands(rig: &Shared) -> Vec<String> {
    rig.lock().unwrap().commands.iter().map(|c| c.split_once(' ').map_or(c.as_str(), |(_, rest)| rest).to_string()).collect()
}

async fn line<S: AsyncRead + Unpin>(stream: &mut BufReader<S>) -> Option<String> {
    let mut text = String::new();
    match stream.read_line(&mut text).await {
        Ok(n) if n > 0 => Some(text.trim_end_matches(['\r', '\n']).to_string()),
        _ => None,
    }
}

/// Serve one connection until the client leaves.
pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(stream: S, rig: Shared) {
    let mut stream = BufReader::new(stream);
    let send = async |stream: &mut BufReader<S>, bytes: Vec<u8>| stream.get_mut().write_all(&bytes).await.is_ok() && stream.get_mut().flush().await.is_ok();
    if !send(&mut stream, b"* OK the test server is ready\r\n".to_vec()).await {
        return;
    }
    while let Some(text) = line(&mut stream).await {
        rig.lock().unwrap().commands.push(text.clone());
        let Some((tag, command)) = text.split_once(' ') else { return };
        let mut out = Vec::new();
        if command.starts_with("LOGIN {") {
            send(&mut stream, b"+ go on\r\n".to_vec()).await;
            let Some(user) = line(&mut stream).await else { return };
            rig.lock().unwrap().commands.push(format!("{tag} (the user) {user}"));
            send(&mut stream, b"+ go on\r\n".to_vec()).await;
            let Some(password) = line(&mut stream).await else { return };
            rig.lock().unwrap().logins += 1;
            out.extend(match password == PASSWORD && user.starts_with("me@example.com ") {
                true => format!("{tag} OK logged in\r\n"),
                false => format!("{tag} NO [AUTHENTICATIONFAILED] no\r\n"),
            }
            .into_bytes());
        } else if command == "CAPABILITY" {
            let idle = if rig.lock().unwrap().idle { " IDLE" } else { "" };
            out.extend(format!("* CAPABILITY IMAP4rev1{idle} UIDPLUS\r\n{tag} OK done\r\n").into_bytes());
        } else if command == "EXAMINE \"INBOX\"" {
            let (v, n, count) = {
                let r = rig.lock().unwrap();
                (r.uidvalidity, r.uidnext, r.mails.len())
            };
            out.extend(format!("* {count} EXISTS\r\n* FLAGS (\\Seen)\r\n* OK [UIDVALIDITY {v}] stable\r\n* OK [UIDNEXT {n}] next\r\n{tag} OK [READ-ONLY] opened\r\n").into_bytes());
        } else if let Some(set) = command.strip_prefix("UID SEARCH UID ") {
            let r = rig.lock().unwrap();
            let top = r.mails.iter().map(|m| m.uid).max();
            // As a real server: `*` is the last message, so `n:*` names it also when it is below `n`.
            let number = |n: &str| if n == "*" { top } else { n.parse::<u32>().ok() };
            let (from, to) = set.split_once(':').unwrap_or((set, set));
            let mut found: Vec<u32> = match (number(from), number(to)) {
                (Some(a), Some(b)) => r.mails.iter().map(|m| m.uid).filter(|u| (a.min(b)..=a.max(b)).contains(u)).collect(),
                _ => Vec::new(),
            };
            if found.is_empty() && to == "*" {
                found.extend(top);
            }
            let list: String = found.iter().map(|u| format!(" {u}")).collect();
            out.extend(format!("* SEARCH{list}\r\n{tag} OK done\r\n").into_bytes());
        } else if let Some((uid, what)) = command.strip_prefix("UID FETCH ").and_then(|r| r.split_once(' ')) {
            let r = rig.lock().unwrap();
            let uid: u32 = uid.parse().unwrap_or(0);
            let mut known = true;
            if let Some((at, m)) = r.mails.iter().enumerate().find(|(_, m)| m.uid == uid) {
                let seq = at + 1;
                if what == "(UID RFC822.SIZE INTERNALDATE)" {
                    out.extend(format!("* {seq} FETCH (RFC822.SIZE {} UID {uid} INTERNALDATE \"{}\")\r\n", m.size, m.arrived).into_bytes());
                } else if let Some(most) = what.strip_prefix("(UID BODY.PEEK[HEADER]<0.").and_then(|r| r.strip_suffix(">)")).and_then(|n| n.parse::<usize>().ok()) {
                    let cut = if r.oversend { m.headers.len() } else { m.headers.len().min(most) };
                    out.extend(format!("* {seq} FETCH (UID {uid} BODY[HEADER]<0> {{{cut}}}\r\n").into_bytes());
                    out.extend(&m.headers[..cut]);
                    out.extend(b")\r\n");
                } else if let Some(most) = what.strip_prefix("(UID BODY.PEEK[]<0.").and_then(|r| r.strip_suffix(">)")).and_then(|n| n.parse::<usize>().ok()) {
                    let whole = [m.headers.as_slice(), m.body.as_slice()].concat();
                    let cut = if r.oversend { whole.len() } else { whole.len().min(most) };
                    out.extend(format!("* {seq} FETCH (UID {uid} BODY[]<0> {{{cut}}}\r\n").into_bytes());
                    out.extend(&whole[..cut]);
                    out.extend(b")\r\n");
                } else {
                    known = false;
                }
            }
            out.extend(match known {
                true => format!("{tag} OK done\r\n"),
                false => format!("{tag} BAD the test server does not know this fetch\r\n"),
            }
            .into_bytes());
        } else if command == "IDLE" {
            send(&mut stream, b"+ idling\r\n* 99 EXISTS\r\n".to_vec()).await;
            let Some(done) = line(&mut stream).await else { return };
            rig.lock().unwrap().commands.push(format!("{tag} {done}"));
            out.extend(format!("{tag} OK idle ended\r\n").into_bytes());
        } else if command == "NOOP" {
            out.extend(format!("{tag} OK done\r\n").into_bytes());
        } else {
            out.extend(format!("{tag} BAD the test server refuses this\r\n").into_bytes());
        }
        if !send(&mut stream, out).await {
            return;
        }
    }
}

/// A client on one end of a pipe and the test server on the other.
pub async fn connected(rig: &Shared) -> crate::mailwatch::imap::Client<tokio::io::DuplexStream> {
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    tokio::spawn(serve(theirs, rig.clone()));
    crate::mailwatch::imap::Client::greet(crate::mailwatch::wire::Wire::new(ours)).await.unwrap()
}
