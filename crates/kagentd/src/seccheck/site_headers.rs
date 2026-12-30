//! The check `headers` (security-checks.md section 17.4): the security headers, cookies and cross-origin answer of `/`, and what plain
//! http on port 80 answers. Three requests; no body is read and no redirect is followed.

use std::collections::HashSet;

use super::checks::Report;
use super::site::{Seen, Words};
use super::site_fetch::{Page, Request, Session, FOREIGN_ORIGIN};

/// 180 days.
const HSTS_MIN: u64 = 15_552_000;
/// How much of a header value stands in the evidence.
const SHOWN: usize = 200;
const ONE_PAGE: &str = "Judged on the answer of / only.";
const HOW: &str = "Set the header in the web server or the application, for every answer.";
const COOKIE: &str = "Set the flag where the cookie is made.";
const ORIGINS: &str = "Allow only the origins of your own list, and never together with credentials for any other.";
const NOT_FOLLOWED: &str = "/ answers with a redirect, which is not followed: the page headers were not judged";

/// Whether a banner names a version: a digit after `/`, or two digits around a dot.
fn names_version(value: &str) -> bool {
    let b = value.as_bytes();
    b.windows(2).any(|w| w[0] == b'/' && w[1].is_ascii_digit()) || b.windows(3).any(|w| w[0].is_ascii_digit() && w[1] == b'.' && w[2].is_ascii_digit())
}

fn max_age(value: &str) -> Option<u64> {
    value.to_ascii_lowercase().split([';', ',']).find_map(|p| p.trim().strip_prefix("max-age=").and_then(|n| n.trim_matches(['\'', ' ']).parse().ok()))
}

/// Each directive of the policy: its name and its sources, lower case.
fn directives(policy: &str) -> Vec<(String, Vec<String>)> {
    let lower = policy.to_ascii_lowercase();
    lower.split([';', ',']).filter_map(|d| {
        let mut words = d.split_whitespace().map(str::to_string);
        Some((words.next()?, words.collect()))
    })
    .collect()
}

struct Judge<'a> {
    seen: &'a mut Seen,
    page: &'a Page,
}

impl Judge<'_> {
    fn add(&mut self, severity: &'static str, title: &'static str, fix: &'static str, rule: &str, header: &str) {
        let value: String = self.page.header(header).map_or_else(|| "(not set)".into(), |v| v.chars().take(SHOWN).collect());
        let evidence = format!("GET https://{}/ answered {}\n{header}: {value}", self.seen.host, self.page.status);
        self.seen.add(Words(severity, title, ONE_PAGE, fix), rule, header, evidence);
    }

    /// What every answer of the site should carry.
    fn every_answer(&mut self) {
        match self.page.header("strict-transport-security") {
            None => self.add("medium", "HTTPS is not enforced by the browser (no HSTS)", HOW, "hsts-missing", "strict-transport-security"),
            Some(v) if max_age(v).is_none_or(|a| a < HSTS_MIN) => self.add("low", "HSTS lasts less than 180 days", HOW, "hsts-short", "strict-transport-security"),
            Some(_) => {}
        }
        for header in ["server", "x-powered-by"] {
            if self.page.header(header).is_some_and(names_version) {
                self.add("low", "A header names the version of the software", "Switch the version banner off.", &format!("banner-{header}"), header);
            }
        }
        self.cookies();
    }

    fn cookies(&mut self) {
        let mut named = HashSet::new();
        for c in self.page.cookies.iter().filter(|c| named.insert(c.name.clone())) {
            let flags = [
                (c.secure, "medium", "A cookie is sent without the Secure flag", "cookie-secure"),
                (c.http_only, "low", "A cookie can be read by scripts (no HttpOnly)", "cookie-httponly"),
                (c.same_site, "low", "A cookie has no SameSite flag", "cookie-samesite"),
            ];
            for (_, severity, title, rule) in flags.into_iter().filter(|f| !f.0) {
                let set = |on: bool| if on { "set" } else { "not set" };
                let evidence = format!("cookie {}: Secure {}, HttpOnly {}, SameSite {}", c.name, set(c.secure), set(c.http_only), set(c.same_site));
                let words = Words(severity, title, "A cookie that scripts must read has no HttpOnly on purpose.", COOKIE);
                self.seen.add(words, &format!("{rule}\0{}", c.name), &format!("cookie {}", c.name), evidence);
            }
        }
    }

    /// What a page that is shown in a browser should carry.
    fn the_page(&mut self) {
        let policy = self.page.header("content-security-policy").map(directives);
        match &policy {
            None => self.add("medium", "No Content-Security-Policy", HOW, "csp-missing", "content-security-policy"),
            Some(all) => {
                let weak = |s: &String| matches!(s.as_str(), "'unsafe-inline'" | "'unsafe-eval'" | "*");
                if all.iter().any(|(name, sources)| matches!(name.as_str(), "default-src" | "script-src" | "object-src") && sources.iter().any(weak)) {
                    self.add("low", "The Content-Security-Policy allows unsafe-inline, unsafe-eval or any source", "Name the sources, and use nonces or hashes for inline scripts.", "csp-weak", "content-security-policy");
                }
            }
        }
        let framing = policy.is_some_and(|all| all.iter().any(|d| d.0 == "frame-ancestors"));
        if !framing && self.page.header("x-frame-options").is_none() {
            self.add("medium", "Other sites may show this page in a frame", "Set frame-ancestors in the policy, or X-Frame-Options.", "framing", "x-frame-options");
        }
        if !self.page.header("x-content-type-options").is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff")) {
            self.add("low", "X-Content-Type-Options is not nosniff", HOW, "nosniff", "x-content-type-options");
        }
        if self.page.header("referrer-policy").is_none_or(|v| v.to_ascii_lowercase().contains("unsafe-url")) {
            self.add("low", "No safe Referrer-Policy", HOW, "referrer", "referrer-policy");
        }
    }
}

/// What the answer to a foreign origin allows.
fn cross_origin(page: &Page, seen: &mut Seen) {
    let allowed = page.header("access-control-allow-origin").unwrap_or("");
    let credentials = page.header("access-control-allow-credentials").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    let reflected = allowed == FOREIGN_ORIGIN;
    let (severity, title) = match () {
        _ if credentials && (reflected || allowed == "*") => ("high", "Any website may read answers with the visitor's login"),
        _ if reflected => ("low", "Any website may read answers (the origin is reflected)"),
        _ => return,
    };
    let evidence = format!("GET https://{}/ with Origin: {FOREIGN_ORIGIN}\naccess-control-allow-origin: {allowed}\ncredentials: {credentials}", seen.host);
    seen.add(Words(severity, title, ONE_PAGE, ORIGINS), "cors", "cross-origin answer", evidence);
}

/// Plain http: no answer is fine; an answer must send the browser to https.
fn plain(page: &Page, seen: &mut Seen) {
    let host = seen.host.clone();
    let (severity, title) = match &page.redirect {
        Some(to) if to.https && to.host == host => return,
        Some(to) if to.https => {
            seen.elsewhere.push(to.host.clone());
            ("info", "Plain http redirects to another host")
        }
        other => {
            seen.elsewhere.extend(other.as_ref().map(|to| to.host.clone()));
            ("medium", "Plain http is served without a redirect to https")
        }
    };
    let to = page.redirect.as_ref().map_or_else(String::new, |to| format!(", redirect to {}://{}", if to.https { "https" } else { "http" }, to.host));
    let evidence = format!("GET http://{host}/ answered {}{to}", page.status);
    seen.add(Words(severity, title, "A proxy in front of the site may answer differently.", "Redirect every plain request to https on the same host."), "plain-http", "port 80", evidence);
}

pub async fn check(session: &Session) -> Report {
    let mut seen = Seen::new(session.host());
    let failed = ask(session, &mut seen).await.err();
    seen.report(failed)
}

async fn ask(session: &Session, seen: &mut Seen) -> Result<(), String> {
    let page = session.send(Request::get("/")).await.map_err(|f| f.why)?;
    let redirected = (300..400).contains(&page.status);
    seen.elsewhere.extend(page.redirect.iter().map(|to| to.host.clone()));
    let broken = page.status >= 500;
    if !broken {
        let mut judge = Judge { seen, page: &page };
        judge.every_answer();
        if !redirected {
            judge.the_page();
        }
    }
    let foreign = session.send(Request { foreign_origin: true, ..Request::get("/") }).await.map_err(|f| f.why)?;
    cross_origin(&foreign, seen);
    match session.send(Request { plain: true, ..Request::get("/") }).await {
        Ok(answer) => plain(&answer, seen),
        Err(fail) if fail.limit => return Err(fail.why),
        Err(_) => seen.note = Some("plain http on port 80 did not answer".into()),
    }
    match () {
        _ if broken => Err(format!("/ answered {}: its headers were not judged", page.status)),
        _ if redirected => Err(NOT_FOLLOWED.into()),
        _ => Ok(()),
    }
}
