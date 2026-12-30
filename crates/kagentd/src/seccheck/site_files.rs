//! The check `public-files` (security-checks.md section 17.5): a fixed table of files a site must not serve. A row is a hit only when
//! the answer is 200 and the start of the content has the row's type, which is tested in the fetcher's memory and dropped. Nothing is
//! guessed from an answer: every path is a line of this table, and each is one whose GET changes nothing on the server (the spec says why). The markers are written from each program's documentation, not recorded.

use super::checks::Report;
use super::site::{Seen, Words};
use super::site_fetch::{Marker, Page, Request, Session};

/// One file that must not be public.
pub struct Row {
    pub path: &'static str,
    pub severity: &'static str,
    pub title: &'static str,
    pub fix: &'static str,
    pub marker: Marker,
}

const CAVEAT: &str = "The content has the type of this file. It was not kept: open it yourself to see what it holds.";
const REMOVE: &str = "Remove the file from the web root, and change every password and key it holds.";
const REPOSITORY: &str = "Do not serve the folder of the version control, and treat the code and its history as read by others.";
const COPY: &str = "Remove the copy from the web root and change the passwords in it.";
const PAGE: &str = "Switch this page off, or let only your own addresses reach it.";
const MANIFEST: &str = "Keep the file outside the web root.";
/// The file that should exist.
pub const SECURITY_TXT: &str = "/.well-known/security.txt";

fn text(start: &[u8]) -> String {
    String::from_utf8_lossy(&start[..start.len().min(64 * 1024)]).into_owned()
}

/// Text that is not a web page: a site's own page must not read as a configuration or a dump.
fn plain(start: &[u8]) -> Option<String> {
    let t = text(start);
    (!t.trim_start().starts_with('<')).then_some(t)
}

fn any_line(start: &[u8], is: impl Fn(&str) -> bool) -> bool {
    plain(start).is_some_and(|t| t.lines().any(|l| is(l.trim_end())))
}

fn env(start: &[u8]) -> bool {
    any_line(start, |line| {
        let line = line.strip_prefix("export ").unwrap_or(line);
        line.split_once('=').is_some_and(|(name, _)| {
            name.len() > 1 && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_') && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
    })
}

fn git_head(start: &[u8]) -> bool {
    let t = text(start);
    let t = t.trim();
    t.starts_with("ref: refs/") || (t.len() == 40 && t.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn git_config(start: &[u8]) -> bool {
    any_line(start, |l| l.trim() == "[core]")
}

fn svn(start: &[u8]) -> bool {
    let first = start.split(|b| *b == b'\n').next().unwrap_or_default();
    let number = first.len() < start.len() && (1..=2).contains(&first.len()) && first.iter().all(u8::is_ascii_digit);
    number || text(start).contains("<wc-entries")
}

fn ds_store(start: &[u8]) -> bool {
    start.starts_with(b"\0\0\0\x01Bud1")
}

fn zip(start: &[u8]) -> bool {
    start.starts_with(b"PK\x03\x04")
}

fn sql(start: &[u8]) -> bool {
    plain(start).is_some_and(|t| ["CREATE TABLE", "INSERT INTO", "-- MySQL dump", "-- MariaDB dump", "-- PostgreSQL database dump"].iter().any(|w| t.contains(w)))
}

fn sqlite(start: &[u8]) -> bool {
    start.starts_with(b"SQLite format 3\0")
}

fn php(start: &[u8]) -> bool {
    text(start).trim_start().starts_with("<?php")
}

fn htpasswd(start: &[u8]) -> bool {
    any_line(start, |l| l.split_once(':').is_some_and(|(user, hash)| !user.is_empty() && !user.contains(' ') && ["$apr1$", "$2y$", "$2a$", "$2b$", "$5$", "$6$", "{SHA}"].iter().any(|h| hash.starts_with(h))))
}

fn server_status(start: &[u8]) -> bool {
    text(start).contains("Apache Server Status")
}

fn server_info(start: &[u8]) -> bool {
    text(start).contains("Apache Server Information")
}

fn phpinfo(start: &[u8]) -> bool {
    let t = text(start);
    t.contains("phpinfo()") && t.contains("PHP Version")
}

fn actuator_env(start: &[u8]) -> bool {
    let t = text(start);
    t.trim_start().starts_with('{') && t.contains("\"propertySources\"")
}

/// The list of endpoints names the heap dump. Asking for the dump itself would make the application write one.
fn actuator_heapdump(start: &[u8]) -> bool {
    let t = text(start);
    t.trim_start().starts_with('{') && t.contains("\"heapdump\"")
}

fn aws(start: &[u8]) -> bool {
    any_line(start, |l| l.trim_start().starts_with("aws_access_key_id"))
}

fn private_key(start: &[u8]) -> bool {
    let t = text(start);
    t.trim_start().starts_with("-----BEGIN") && t.lines().next().is_some_and(|l| l.contains("PRIVATE KEY"))
}

fn compose(start: &[u8]) -> bool {
    any_line(start, |l| l == "services:")
}

fn npmrc(start: &[u8]) -> bool {
    any_line(start, |l| l.starts_with("registry=") || (l.starts_with("//") && l.contains(":_authToken=")))
}

fn composer(start: &[u8]) -> bool {
    let t = text(start);
    t.trim_start().starts_with('{') && t.contains("\"content-hash\"")
}

fn metrics(start: &[u8]) -> bool {
    plain(start).is_some_and(|t| t.contains("# HELP ") && t.contains("# TYPE "))
}

const fn row(path: &'static str, severity: &'static str, title: &'static str, fix: &'static str, marker: Marker) -> Row {
    Row { path, severity, title, fix, marker }
}

pub const FILES: [Row; 23] = [
    row("/.env", "high", "The environment file is public", REMOVE, env),
    row("/.git/HEAD", "high", "The git folder is public", REPOSITORY, git_head),
    row("/.git/config", "high", "The git configuration is public", REPOSITORY, git_config),
    row("/.svn/entries", "medium", "The Subversion folder is public", REPOSITORY, svn),
    row("/.DS_Store", "low", "A macOS folder listing is public", MANIFEST, ds_store),
    row("/backup.zip", "high", "A backup archive is public", COPY, zip),
    row("/backup.sql", "high", "A database backup is public", COPY, sql),
    row("/dump.sql", "high", "A database dump is public", COPY, sql),
    row("/db.sqlite3", "high", "A database file is public", COPY, sqlite),
    row("/config.php.bak", "high", "A copy of a configuration file is public", COPY, php),
    row("/wp-config.php.bak", "high", "A copy of the WordPress configuration is public", COPY, php),
    row("/.htpasswd", "high", "The password file of the web server is public", REMOVE, htpasswd),
    row("/server-status", "medium", "The server status page is public", PAGE, server_status),
    row("/server-info", "medium", "The server information page is public", PAGE, server_info),
    row("/phpinfo.php", "medium", "A phpinfo page is public", PAGE, phpinfo),
    row("/actuator/env", "high", "The application's environment is public", PAGE, actuator_env),
    row("/actuator", "high", "The heap dump endpoint is listed as public", PAGE, actuator_heapdump),
    row("/.aws/credentials", "high", "Cloud credentials are public", REMOVE, aws),
    row("/id_rsa", "high", "A private key is public", REMOVE, private_key),
    row("/docker-compose.yml", "medium", "The container setup is public", MANIFEST, compose),
    row("/.npmrc", "medium", "The package manager settings are public", REMOVE, npmrc),
    row("/composer.lock", "low", "The list of packages and versions is public", MANIFEST, composer),
    row("/metrics", "low", "The application's metrics are public", PAGE, metrics),
];

pub async fn check(session: &Session) -> Report {
    let mut seen = Seen::new(session.host());
    let failed = ask(session, &mut seen).await.err();
    seen.report(failed)
}

/// The answers of a run that say nothing about their path.
#[derive(Default)]
struct Unjudged {
    count: usize,
    /// Of them, those answered 429 or a server error.
    errors: usize,
    /// The other host the first redirect named.
    moved: Option<String>,
}

impl Unjudged {
    /// Whether `page` says nothing: 429, a server error, a challenge or a redirect to another host. A plain 403 is an answer.
    fn takes(&mut self, page: &Page, seen: &mut Seen) -> bool {
        let error = page.status == 429 || page.status >= 500;
        let moved = page.moved_to(&seen.host).map(str::to_string);
        if !error && moved.is_none() && !page.challenged() {
            return false;
        }
        if let Some(to) = moved {
            seen.elsewhere.push(to.clone());
            self.moved.get_or_insert(to);
        }
        self.count += 1;
        self.errors += usize::from(error);
        true
    }

    fn why(&self) -> String {
        match &self.moved {
            Some(host) => format!("the site redirects to {host}: register that name as a target"),
            None => format!("{} paths were not judged: the site answered them with a challenge, 429, a server error or as it answers any path", self.count),
        }
    }
}

async fn ask(session: &Session, seen: &mut Seen) -> Result<(), String> {
    // What does the site answer for a path that cannot exist?
    let markers: Vec<Marker> = FILES.iter().map(|f| f.marker).collect();
    let random = format!("/kagent-check-{}", uuid::Uuid::new_v4().simple());
    let base = session.send(Request { markers: &markers, ..Request::get(&random) }).await.map_err(|f| f.why)?;
    let mut unjudged = Unjudged::default();
    let blind = unjudged.takes(&base, seen);
    let mut rows = 0;
    for (i, file) in FILES.iter().enumerate() {
        let one = [file.marker];
        let page = session.send(Request { markers: &one, ..Request::get(file.path) }).await.map_err(|f| f.why)?;
        if unjudged.takes(&page, seen) {
            seen.skip(file.path);
            rows += 1;
            continue;
        }
        if page.status != 200 || page.hits.first() != Some(&true) {
            continue;
        }
        // A site that answers any path with the same kind of content says nothing about this one.
        if base.status == 200 && base.hits.get(i) == Some(&true) {
            seen.skip(file.path);
            unjudged.count += 1;
            rows += 1;
            continue;
        }
        let length = page.length.map_or_else(|| "an unannounced number of".into(), |n| n.to_string());
        let evidence = format!(
            "GET https://{}{} answered 200, {length} bytes, content type '{}'.\nThe start of the content has the type of this file. The content is not kept.",
            seen.host, file.path, page.content_type
        );
        seen.add(Words(file.severity, file.title, CAVEAT, file.fix), file.path, file.path, evidence);
    }
    let page = session.send(Request { head: true, ..Request::get(SECURITY_TXT) }).await.map_err(|f| f.why)?;
    if unjudged.takes(&page, seen) {
        seen.skip(SECURITY_TXT);
    } else if matches!(page.status, 404 | 410) {
        let words = Words("info", "No security.txt: nobody is told where to report a weakness", "It is a convention, not a fault.", "Add /.well-known/security.txt with a Contact line (RFC 9116).");
        seen.add(words, SECURITY_TXT, SECURITY_TXT, format!("HEAD https://{}{SECURITY_TXT} answered {}", seen.host, page.status));
    }
    let note = format!("{} fixed paths asked", FILES.len() + 1);
    seen.note = Some(match unjudged.count {
        0 => note,
        n => format!("{note}, {n} not judged"),
    });
    if blind || rows * 2 > FILES.len() || unjudged.errors > 0 {
        return Err(unjudged.why());
    }
    Ok(())
}
