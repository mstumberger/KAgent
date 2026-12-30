//! What the checks of a site share (security-checks.md section 17): the one way a check of the table is started on a host, and how a
//! finding and a report of one are made. It opens no connection: that is `site_fetch`.

use super::checks::{self, Found, NewAsset, Outcome, Report};
use super::site_fetch::{Env, Session};
use super::{site_files, site_headers, site_tls};

/// One site check on a registered, proven host. A name that may not be asked is a failure, never a clean result.
pub async fn run(check: &str, host: &str, env: &Env) -> Report {
    match Session::open(env, host).await {
        Ok(session) => on(check, &session, env.now).await,
        Err(why) => Report::ended(Outcome::Failed(why)),
    }
}

pub async fn on(check: &str, session: &Session, now: i64) -> Report {
    match check {
        checks::TLS => site_tls::check(session, now).await,
        checks::HEADERS => site_headers::check(session).await,
        checks::PUBLIC_FILES => site_files::check(session).await,
        // Fail closed (T-16).
        _ => Report::ended(Outcome::Failed("this check does not run on this target".into())),
    }
}

/// The fixed words of a finding: severity, title, caveat, fix.
#[derive(Clone, Copy)]
pub struct Words(pub &'static str, pub &'static str, pub &'static str, pub &'static str);

/// What a check found so far.
pub struct Seen {
    pub host: String,
    pub found: Vec<Found>,
    /// Hosts a redirect named: assets, never checked (T-14).
    pub elsewhere: Vec<String>,
    /// The places that could not be looked at.
    unjudged: Vec<Vec<u8>>,
    pub note: Option<String>,
}

impl Seen {
    pub fn new(host: &str) -> Self {
        Self { host: host.to_string(), found: Vec::new(), elsewhere: Vec::new(), unjudged: Vec::new(), note: None }
    }

    /// `rule` tells the finding apart on this host; `what` is how the place is shown.
    pub fn add(&mut self, words: Words, rule: &str, what: &str, evidence: String) {
        let place = format!("{}: {what}", self.host);
        let raw = self.raw(rule);
        let Words(severity, title, caveat, fix) = words;
        self.found.push(Found { severity, title, place, raw, caveat, fix, evidence, asset: "host" });
    }

    fn raw(&self, rule: &str) -> Vec<u8> {
        [self.host.as_str(), rule].join("\0").into_bytes()
    }

    /// What `rule` would find was not looked at: an older finding of it is not fixed.
    pub fn skip(&mut self, rule: &str) {
        let raw = self.raw(rule);
        self.unjudged.push(raw);
    }

    /// `failed` keeps what was found and fixes nothing.
    pub fn report(self, failed: Option<String>) -> Report {
        let mut report = Report::ended(failed.map_or(Outcome::Ran, Outcome::Failed));
        report.assets.push(NewAsset { kind: "host", value: self.host.clone(), raw: None, parent: None, in_scope: true });
        let under = Some(("host", self.host.clone()));
        report.assets.extend(self.elsewhere.into_iter().filter(|h| *h != self.host).map(|h| NewAsset { kind: "host", value: h, raw: None, parent: under.clone(), in_scope: false }));
        report.found = self.found;
        report.unjudged = self.unjudged;
        report.note = self.note;
        report
    }
}
