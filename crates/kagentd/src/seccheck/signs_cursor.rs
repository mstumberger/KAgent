//! Where the logs of a server were read up to (security-checks.md section 19.2; security work): for the web log the file's inode and the
//! bytes taken, for the journal the time of the last line. It takes the two rows of an answer and gives back only the new, whole lines.

use chrono::DateTime;
use serde::{Deserialize, Serialize};

use super::signs_read::Row;

pub const ACCESS_CAP: usize = 512 * 1024;
pub const AUTH_CAP: usize = 256 * 1024;
/// Behind this many passes in a row, the position jumps to the end.
pub const BEHIND_MAX: u8 = 3;
/// A position past the end of any file: a first pass takes the size only. The script starts no `tail` for it (ext4 refuses such a
/// position). Also the bound for a size and a clock.
pub const FAR: u64 = 999_999_999_999_999;

pub const STARTED: &str = "the first look: nothing written before it is judged";
pub const ROTATED: &str = "the log was rotated: lines between the passes may be missing";
/// Said after the number of bytes of a jump to the end.
pub const WEB_SKIPPED: &str = "bytes of the web log were skipped";
pub const WEB_BEHIND: &str = "behind: the web log grew faster than it was read";
pub const LOGINS_BEHIND: &str = "behind: the login log grew faster than it was read";
pub const LOGINS_SKIPPED: &str = "the login lines up to now were skipped";
pub const WEB_RIGHTS: &str = "the web log needs rights: on the server, run usermod -aG adm <user> as root";
pub const LOGINS_RIGHTS: &str = "the login log needs rights: on the server, run usermod -aG systemd-journal <user> as root";
pub const NO_WEB_LOG: &str = "there is no /var/log/nginx/access.log";
pub const NOT_A_FILE_LOG: &str = "/var/log/nginx/access.log is not a regular file: it is not read";
pub const NO_JOURNAL: &str = "there is no journalctl";
pub const WEB_FAILED: &str = "the web log could not be read";
pub const WEB_SHORT: &str = "not everything of the web log could be read";
pub const LOGINS_FAILED: &str = "the login log could not be read";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Cursor {
    /// `None`: the web log was never seen.
    pub inode: Option<u64>,
    /// Bytes of that file that were taken.
    pub offset: u64,
    /// The time of the last login line, or of the first look.
    pub since: Option<u64>,
    /// How many lines of that second were taken.
    pub seen: u32,
    pub web_behind: u8,
    pub logins_behind: u8,
}

/// The time a `short-iso` line of the journal begins with.
pub fn stamp(line: &[u8]) -> Option<u64> {
    let first = line.split(|b| *b == b' ').next()?;
    let text = std::str::from_utf8(first).ok()?;
    DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%z").ok().and_then(|t| u64::try_from(t.timestamp()).ok())
}

/// Up to and with the last line end.
fn whole(bytes: &[u8]) -> usize {
    bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}

/// `inode size`, then the bytes of the read.
fn stat(said: &[u8]) -> Option<(u64, u64, &[u8])> {
    let end = said.iter().position(|b| *b == b'\n')?;
    let (inode, size) = std::str::from_utf8(&said[..end]).ok()?.split_once(' ')?;
    Some((inode.parse().ok()?, size.parse().ok()?, &said[end + 1..]))
}

impl Cursor {
    /// The `S` of the next read.
    pub fn since(&self, now: u64) -> u64 {
        self.since.unwrap_or(now)
    }

    /// The `O` of the next read.
    pub fn from(&self) -> u64 {
        match self.inode {
            Some(_) => self.offset.saturating_add(1),
            None => FAR,
        }
    }

    /// The new whole lines of the web log.
    pub fn take_web(&mut self, row: &Row, notes: &mut Vec<String>) -> Vec<u8> {
        let mut note = |n: &str| notes.push(n.to_string());
        let said = match row {
            Row::Said(said) => said,
            Row::NeedsRights => {
                // What piles up meanwhile is not read later.
                (self.inode, self.offset, self.web_behind) = (None, 0, 0);
                note(WEB_RIGHTS);
                return Vec::new();
            }
            Row::NotAFile => {
                note(NOT_A_FILE_LOG);
                return Vec::new();
            }
            Row::NotThere => {
                note(NO_WEB_LOG);
                return Vec::new();
            }
            Row::Failed => {
                note(WEB_FAILED);
                return Vec::new();
            }
        };
        // A size past the bound is not a file's: the row is failed.
        let Some((inode, size, bytes)) = stat(said).filter(|s| s.1 <= FAR) else {
            note(WEB_FAILED);
            return Vec::new();
        };
        match self.inode {
            None => {
                (self.inode, self.offset) = (Some(inode), size);
                note(STARTED);
                Vec::new()
            }
            Some(held) if held != inode || size < self.offset => {
                (self.inode, self.offset, self.web_behind) = (Some(inode), 0, 0);
                note(ROTATED);
                Vec::new()
            }
            Some(_) => {
                let full = bytes.len() >= ACCESS_CAP;
                let mut taken = whole(bytes);
                // One line longer than a whole read: it is passed over, else the position would never move.
                if full && taken == 0 {
                    taken = bytes.len();
                }
                let short = full && self.offset.saturating_add(bytes.len() as u64) < size;
                self.offset = self.offset.saturating_add(taken as u64);
                if short {
                    self.web_behind += 1;
                    note(WEB_BEHIND);
                    if self.web_behind >= BEHIND_MAX {
                        note(&format!("{} {WEB_SKIPPED}", size.saturating_sub(self.offset)));
                        (self.offset, self.web_behind) = (size, 0);
                    }
                } else {
                    self.web_behind = 0;
                    if !full && self.offset.saturating_add((bytes.len() - taken) as u64) < size {
                        note(WEB_SHORT);
                    }
                }
                bytes[..taken].to_vec()
            }
        }
    }

    /// The new whole lines of the login log.
    pub fn take_logins(&mut self, row: &Row, now: u64, notes: &mut Vec<String>) -> Vec<u8> {
        let mut note = |n: &str| notes.push(n.to_string());
        let said = match row {
            Row::Said(said) => said,
            other => {
                note(match other {
                    Row::NeedsRights => LOGINS_RIGHTS,
                    Row::NotThere => NO_JOURNAL,
                    _ => LOGINS_FAILED,
                });
                // A first look sets the time; rights that are missing move it on, so the past is not read once they are given.
                if self.since.is_none() || matches!(other, Row::NeedsRights) {
                    (self.since, self.seen) = (Some(now), 0);
                }
                return Vec::new();
            }
        };
        let Some(since) = self.since else {
            (self.since, self.seen) = (Some(now), 0);
            return Vec::new();
        };
        // `now` is the server's time: the position is never past it, whatever a line is stamped or however the clock was set.
        let since = since.min(now);
        let (mut skip, mut last, mut count) = (self.seen, since, self.seen);
        let mut out = Vec::new();
        for line in said[..whole(said)].split_inclusive(|b| *b == b'\n') {
            match stamp(line) {
                // `--since` gives the last second again.
                Some(at) if at == since && skip > 0 => {
                    skip -= 1;
                    continue;
                }
                Some(at) if at > last && at <= now => (last, count) = (at, 1),
                Some(at) if at == last => count += 1,
                _ => {}
            }
            out.extend_from_slice(line);
        }
        (self.since, self.seen) = (Some(last), count);
        if said.len() >= AUTH_CAP {
            self.logins_behind += 1;
            note(LOGINS_BEHIND);
            if self.logins_behind >= BEHIND_MAX {
                note(LOGINS_SKIPPED);
                (self.since, self.seen, self.logins_behind) = (Some(now), 0, 0);
            }
        } else {
            self.logins_behind = 0;
        }
        out
    }
}
