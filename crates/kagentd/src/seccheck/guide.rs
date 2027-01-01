//! The hardening guide (security-checks.md section 20.5): points in our own plain words, each with the check of the table that covers it or
//! "by hand". A covered point shows what that check's last run said for each target, never that anything is safe.

use serde_json::{json, Value};

use super::checks::{self, Check};
use super::settings::Target;
use super::{internal, Refusal, SecCheck};
use crate::net::guard::clean;

pub const BY_HAND: &str = "by hand";

pub struct Point {
    pub id: &'static str,
    pub point: &'static str,
    pub why: &'static str,
    /// The id of a check, or `BY_HAND`.
    pub covered_by: &'static str,
    /// Also for a covered point: a second look of the owner's own.
    pub how: &'static str,
}

const fn p(id: &'static str, point: &'static str, why: &'static str, covered_by: &'static str, how: &'static str) -> Point {
    Point { id, point, why, covered_by, how }
}

pub const POINTS: &[Point] = &[
    p("own", "Check only what is yours, and prove it", "Looking at somebody else's site or server without their leave can harm them and is not allowed.", checks::PROOF, "Make sure you can change a file on it: that is what the proof asks."),
    p("tracked", "Know what each repository holds", "Nobody can guard files they do not know are there.", checks::INVENTORY, "Run git ls-files in the folder and read the list."),
    p("secrets-now", "No keys or passwords in the code", "Whoever gets a copy of the code gets the keys with it.", checks::SECRETS, "Search the files for words like key, token and password."),
    p("secrets-past", "No keys or passwords left in the history", "Removing a line does not remove it from older commits.", checks::HISTORY, "Search the history with git log -S and a piece of a key you know; change every key that was ever committed."),
    p("unsafe-files", "No key files in git, no debug or open settings in production", "One tracked file or one loose setting can hand out the whole system.", checks::FILES, "Look at .env and key files, debug switches, allowed hosts and origins, and what your containers may reach."),
    p("tls", "A valid certificate and current TLS on every site", "Without it, others on the way can read and change what your users send.", checks::TLS, "Open the site in a browser, look at the certificate and its end date."),
    p("headers", "The browser is told to be careful", "Security headers and cookie flags stop a whole class of tricks in the browser.", checks::HEADERS, "Look at the response headers of a page in the browser's developer tools."),
    p("public-files", "The site serves no private files", "A left .git folder, a backup or an environment file gives away code and keys.", checks::PUBLIC_FILES, "Ask for /.git/HEAD and /.env on your site: neither should answer with content."),
    p("ports", "Only what must be reached listens", "Every open port is one more door; a database open to everyone is a wide one.", checks::SERVER_LISTEN, "Run ss -tln on the server and explain every line that is not on 127.0.0.1."),
    p("ssh", "Logins over ssh use keys, not passwords", "Passwords are guessed all day long by machines.", checks::SERVER_SSH, "Run sshd -T on the server and read the lines about passwords and root."),
    p("updates", "Security updates are installed", "A known hole stays open until the fix is installed.", checks::SERVER_UPDATES, "Ask the server's package manager for the list of pending updates."),
    p("services", "Services run, a firewall is on, containers are kept narrow", "A service that failed may be the one that protects or logs; a container with too much reach is as good as the server.", checks::SERVER_SERVICES, "Look at failed units, the firewall's rules and the published container ports."),
    p("files-disk", "Secret files are closed to others and the disk has room", "A readable key file is a leaked one, and a full disk stops logs and backups.", checks::SERVER_FILES, "Look at the modes of key and environment files, and at df -h."),
    p("logs-there", "The server's logs reach back before today", "With no past logs nobody can tell what happened.", checks::SERVER_LOGS, "Open the login log and look at the date of its first line."),
    p("second-factor", "A second factor on every admin login", "A leaked password alone must not be enough.", BY_HAND, "List every place you can log in as admin (hosting, domain, mail, code, server panel) and switch the second factor on in each."),
    p("object-owner", "Every request for an object checks who owns it", "Changing a number in an address must never show somebody else's data.", BY_HAND, "Log in as one test user and ask for the records of another by their ids: every request must be refused."),
    p("limits", "Limits per source and per account, with a lock that grows, on login, recovery and sensitive routes", "Without a limit, passwords and recovery codes can be tried without end.", BY_HAND, "Try a wrong password many times on a test account and see that the wait grows, for that account and from that address."),
    p("decoys", "Decoy paths on a server whose logs are watched", "Nobody honest asks for an address that nothing links to, so a request for one is an early sign of somebody looking for hidden things.", BY_HAND, "On the page Security checks, under the server, switch on the watching of its logs, press Make decoy paths and put the lines shown into its robots.txt."),
    p("surprises", "No surprises in the list of subdomains and open services", "A forgotten subdomain or service is not updated and not watched.", BY_HAND, "List every subdomain in your DNS and every service that answers from outside, and remove what you do not use."),
    p("restore", "A backup that was restored once as a test", "A backup nobody ever restored may not be one.", BY_HAND, "Restore the latest backup into an empty place and open the data."),
    p("least-rights", "Keys have the least rights they need and a date to be changed", "A stolen key can do only what it was allowed, and only until it is changed.", BY_HAND, "Write down each key, what it may do and when it is changed next; take away what it does not need."),
    p("packages", "The packages your products use are updated on a schedule", "Holes are found in libraries all the time.", BY_HAND, "Pick a day each month, list outdated packages with your package manager and update them."),
    p("logs-long", "Logs are kept long enough to look back", "A break-in is often noticed weeks later.", BY_HAND, "Decide how many weeks each log is kept, for your products too, and check the oldest entry."),
    p("who-acts", "You know who is called and what is switched off when an alert is real", "Deciding this during an incident loses hours.", BY_HAND, "Write one page: who decides, how to reach them, which keys to revoke and which services to stop."),
    p("staging", "Staging is separated from production", "A test system is usually weaker and must not lead to real data.", BY_HAND, "Check that staging has its own keys and database and cannot reach production."),
    p("accounts", "Nobody shares an account", "A shared login cannot be taken away from one person and does not say who did what.", BY_HAND, "Give each person their own account and remove the ones nobody uses."),
];

fn date(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%d").to_string()
}

impl SecCheck {
    /// What the last run of `check` on `target` said, in words.
    fn last_said(&self, target: &Target, check: &Check) -> Result<String, Refusal> {
        if check.id == checks::PROOF {
            let proof = self.store.proof(target).map_err(internal)?;
            let at = proof.last_success.map(|at| format!(", {}", date(at))).unwrap_or_default();
            return Ok(match proof.state(self.now()).word() {
                "proven" => format!("proven{at}"),
                "lapsed" => format!("the proof has lapsed{at}"),
                _ => "not proven".into(),
            });
        }
        let Some((outcome, at, partial)) = self.store.last_of(&target.id, check.id).map_err(internal)? else {
            return Ok("not run".into());
        };
        let on = date(at);
        Ok(match outcome.as_str() {
            "ran" if check.id == checks::INVENTORY => format!("last run listed the files, {on}"),
            "ran" => {
                let found = self.store.findings(Some(&target.id), None, self.now()).map_err(internal)?;
                // What an earlier run found in a place this one did not read is not of this run.
                let count = found.iter().filter(|f| f.check == check.id && f.state != "fixed" && f.last_seen >= at).count();
                let some = if partial { ", some of it was not read" } else { "" };
                match count {
                    0 => format!("last run found nothing{some}, {on}"),
                    n => format!("last run found {n}{some}, {on}"),
                }
            }
            "skipped" => format!("last run was skipped, {on}"),
            "failed" => format!("last run failed, {on}"),
            _ => "running now".into(),
        })
    }

    /// The points with, for a covered one, a line per target its check applies to.
    pub fn guide(&self) -> Result<Value, Refusal> {
        let targets = self.config().targets;
        let mut points = Vec::new();
        for point in POINTS {
            let check = checks::check(point.covered_by);
            let mut results = Vec::new();
            for c in check.into_iter() {
                for t in targets.iter().filter(|t| c.kinds.contains(&t.kind)) {
                    results.push(json!({"target": clean::line(&t.label, 60), "said": self.last_said(t, c)?}));
                }
            }
            let mut v = json!({"id": point.id, "point": point.point, "why": point.why, "coveredBy": point.covered_by, "howToCheckByHand": point.how, "results": results});
            if let Some(c) = check {
                v["check"] = json!(c.title);
            }
            points.push(v);
        }
        Ok(json!({"points": points}))
    }
}
