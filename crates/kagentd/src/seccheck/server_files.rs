//! `server-files` and `server-logs` (security-checks.md section 18.3): modes and owners of a fixed set of files, full disks, and how far
//! back the logs reach. No file is read: a line holds a mode, an owner, a size, a date and a path, and only a path that fits is kept.

use super::server_judged::{word, Hit, Judged};
use super::server_rows::Rows;

const DAY: i64 = 86_400;
/// Logs that reach back less than this are short.
pub const HISTORY_DAYS: i64 = 30;
pub const DISK_FULL_PERCENT: u32 = 90;
const LISTED: usize = 50;
/// Where the rows that search end their list (`head -n 200`).
const ROW_LINES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub mode: u32,
    pub owner: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    Shadow,
    /// Public keys: who may change it matters, not who reads it.
    Authorized,
    Key,
    Env,
    Site,
}

/// What a path of a row is; a path that is none of them is not kept.
pub fn kind_of(row: &str, path: &str) -> Option<Secret> {
    if !path.starts_with('/') || path.len() > 300 || path.chars().any(char::is_whitespace) {
        return None;
    }
    let name = path.rsplit('/').next()?;
    match row {
        "secrets" if path == "/etc/shadow" => Some(Secret::Shadow),
        "secrets" if path.starts_with("/etc/ssh/ssh_host_") && name.ends_with("_key") => Some(Secret::Key),
        "secrets" if path.ends_with("/.ssh/authorized_keys") => Some(Secret::Authorized),
        "secrets" if path.contains("/.ssh/id_") && !name.ends_with(".pub") => Some(Secret::Key),
        "nginx-keys" if path.starts_with("/etc/nginx/") && name.ends_with(".key") => Some(Secret::Key),
        "envs" if ["/srv/", "/opt/", "/var/www/"].iter().any(|d| path.starts_with(d)) && name == ".env" => Some(Secret::Env),
        "sites" if path.starts_with("/etc/nginx/") => Some(Secret::Site),
        _ => None,
    }
}

/// `mode owner size path`.
pub fn file(line: &str) -> Option<File> {
    let mut parts = line.splitn(4, ' ');
    let mode = u32::from_str_radix(parts.next()?, 8).ok().filter(|m| *m <= 0o7777)?;
    let owner = word(parts.next()?, "_.-$")?;
    parts.next()?.parse::<u64>().ok()?;
    Some(File { mode, owner, path: parts.next()?.to_string() })
}

pub fn open_file(part: &'static str, kind: Secret, f: &File) -> Option<Hit> {
    let writable = f.mode & 0o022 != 0;
    let readable = f.mode & 0o004 != 0;
    let (open, severity, title, fix) = match kind {
        Secret::Shadow => (writable || readable, "high", "The password file is open to others", "Set it to 640 or 600, owned by root."),
        Secret::Key => (writable || readable, "high", "A private key is open to others", "Set it to 600, and make a new key if others could have read it."),
        Secret::Env => (writable || readable, "medium", "A file with secrets is open to others", "Let only the account that needs it read it (600 or 640)."),
        Secret::Authorized => (writable, "high", "Others can add their own login keys", "Set the file to 600."),
        Secret::Site => (f.mode & 0o002 != 0, "medium", "Anyone on the server can change an nginx site", "Set it to 644, owned by root."),
    };
    open.then(|| Hit { part, severity, title, key: f.path.clone(), place: format!("{} (mode {:o}, owner {})", f.path, f.mode, f.owner), caveat: "Judged by the mode of the file; its content was not read.", fix })
}

/// The disks of `df -P` over the limit; what lives in memory or in an image is not one.
pub fn full_disks(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(source) = parts.next() else { continue };
        if ["tmpfs", "devtmpfs", "overlay", "squashfs", "efivarfs", "udev", "shm"].contains(&source) || source.starts_with("/dev/loop") {
            continue;
        }
        let Some(percent) = parts.nth(3).and_then(|p| p.strip_suffix('%')).and_then(|p| p.parse::<u32>().ok()) else { continue };
        let mount = parts.collect::<Vec<_>>().join(" ");
        if percent > DISK_FULL_PERCENT && mount.starts_with('/') {
            out.push(Hit { part: "disk", severity: "medium", title: "A disk is nearly full", key: mount.clone(), place: format!("{mount} is {percent} percent full"), caveat: "A full disk stops logs and services.", fix: "Free space or make the disk larger." });
        }
    }
    out
}

pub fn files(rows: &Rows) -> Judged {
    let mut out = Judged::default();
    let sets = [
        ("secrets", "the modes of the secret files", "sudo stat -c '%a %U %n' /etc/shadow /etc/ssh/ssh_host_*_key"),
        ("nginx-keys", "the key files of nginx", "sudo find /etc/nginx -maxdepth 3 -name '*.key' -ls"),
        ("envs", "the .env files of web folders", "sudo find /srv /opt /var/www -maxdepth 3 -name .env -ls"),
        ("sites", "the nginx site files", "ls -lL /etc/nginx/sites-enabled /etc/nginx/conf.d"),
    ];
    for (row, what, command) in sets {
        // Only the two rows that search folders give a part of an answer.
        let text = match rows.partial(row).filter(|_| matches!(row, "nginx-keys" | "envs")) {
            Some(text) => {
                out.answer();
                out.not_checked(row, what, "some folders could not be searched", command);
                text
            }
            None => {
                let Some(text) = out.read(rows, row, row, what, command) else { continue };
                text
            }
        };
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        // The password file is on every server: a row without one line was not read.
        if row == "secrets" && lines.is_empty() {
            out.not_checked(row, what, "nothing came back", command);
        }
        let found: Vec<(Secret, File)> = lines.iter().filter_map(|l| file(l)).filter_map(|f| kind_of(row, &f.path).map(|k| (k, f))).collect();
        if found.len() < lines.len() {
            out.not_checked(row, what, "not every name was understood", command);
        }
        if row == "sites" {
            out.counts.push(format!("{} nginx site files seen; their content is not read (nginx settings are a later part)", found.len()));
        }
        let open: Vec<Hit> = found.iter().filter_map(|(kind, f)| open_file(row, *kind, f)).collect();
        if open.len() > LISTED || (matches!(row, "nginx-keys" | "envs") && lines.len() >= ROW_LINES) {
            out.cut(row, what, command);
        }
        out.hits.extend(open.into_iter().take(LISTED));
    }
    out.counts.push("folders the ssh user cannot open were not searched".into());
    if let Some(text) = out.read(rows, "disk", "disk", "disk space", "df -P") {
        let full = full_disks(text);
        if full.len() > LISTED {
            out.cut("disk", "disk space", "df -P");
        }
        out.hits.extend(full.into_iter().take(LISTED));
    }
    let command = "sudo grep -c . ~/.ssh/authorized_keys";
    if let Some(n) = out.read(rows, "key-count", "key-count", "the number of login keys", command).and_then(|t| t.trim().parse::<u32>().ok()) {
        out.counts.push(format!("{n} login keys in authorized_keys of the ssh user"));
    }
    out
}

/// `size mtime path` of the log files: how many there are of each set, and the oldest time.
pub fn log_files(text: &str, wanted: &[&str]) -> (usize, Option<i64>) {
    let times: Vec<i64> = text
        .lines()
        .filter_map(|l| {
            let mut parts = l.splitn(3, ' ');
            parts.next()?.parse::<u64>().ok()?;
            let time = parts.next()?.parse::<i64>().ok()?;
            let path = parts.next()?;
            wanted.iter().any(|w| path.starts_with(w)).then_some(time)
        })
        .collect();
    (times.len(), times.iter().copied().min())
}

/// The days the files of a log reach back; one file alone does not tell it.
fn reach((count, oldest): (usize, Option<i64>), now: i64) -> Option<i64> {
    oldest.filter(|_| count > 1).map(|t| (now - t) / DAY)
}

pub fn short_history(part: &'static str, title: &'static str, days: i64) -> Option<Hit> {
    (days < HISTORY_DAYS).then(|| Hit {
        part,
        severity: "low",
        title,
        key: "history".to_string(),
        place: format!("they reach back {days} days"),
        caveat: "After a break-in, older logs are what shows when it began and what was done.",
        fix: "Keep at least 30 days of logs (logrotate, or SystemMaxUse of the journal).",
    })
}

/// The date of the journal's oldest line as days before `now`.
pub fn days_since(date: &str, now: i64) -> Option<i64> {
    let day = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    Some((now - day.and_hms_opt(0, 0, 0)?.and_utc().timestamp()).max(0) / DAY)
}

/// `56.0M` of `journalctl --disk-usage`.
pub fn journal_size(text: &str) -> Option<&str> {
    let size = text.split_once("take up ")?.1.split_whitespace().next()?;
    let number = size.trim_end_matches(['B', 'K', 'M', 'G', 'T']);
    (number.len() < size.len() && number.parse::<f64>().is_ok()).then_some(size)
}

pub fn logs(rows: &Rows, now: i64) -> Judged {
    let mut out = Judged::default();
    let command = "sudo journalctl --disk-usage";
    if let Some(size) = out.read(rows, "journal-size", "journal-size", "the size of the journal", command).and_then(journal_size) {
        out.counts.push(format!("the journal holds {size}"));
    }
    let (what, command) = ("how far back the login logs reach", "sudo journalctl --system -o short-iso | head -n 1");
    let journal = out.read(rows, "journal-first", "logs-login", what, command).and_then(|t| days_since(t, now));
    let Some(text) = out.read(rows, "logs", "logs-web", "the log files", "sudo ls -l /var/log /var/log/nginx") else {
        out.not_checked("logs-login", what, "no answer", command);
        return out;
    };
    let login = log_files(text, &["/var/log/auth.log", "/var/log/secure"]);
    match journal.into_iter().chain(reach(login, now)).max() {
        Some(days) => {
            out.counts.push(format!("login logs reach back {days} days"));
            out.hits.extend(short_history("logs-login", "Login logs reach back less than 30 days", days));
        }
        None if rows.not_there("journal-first") && login.0 == 0 => {
            out.hits.push(Hit { part: "logs-login", severity: "low", title: "No login log is kept", key: "none".into(), place: "no journal and no auth or secure log".into(), caveat: "After a break-in nothing would show who logged in.", fix: "Switch on the journal or a system logger." });
        }
        None => out.not_checked("logs-login", what, "not told by what the login can see", command),
    }
    let web = log_files(text, &["/var/log/nginx/access.log"]);
    match reach(web, now) {
        Some(days) => {
            out.counts.push(format!("web access logs reach back {days} days"));
            out.hits.extend(short_history("logs-web", "Web access logs reach back less than 30 days", days));
        }
        None if web.0 > 0 => out.not_checked("logs-web", "how far back the web logs reach", "one file does not tell it", "sudo head -n 1 /var/log/nginx/access.log"),
        // None seen: there may be none, or the folder is closed to the login. What was found before stays.
        None => out.not_checked("logs-web", "web access logs", "none seen", "sudo ls -l /var/log/nginx"),
    }
    out
}
