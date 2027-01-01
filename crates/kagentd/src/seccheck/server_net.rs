//! `server-listen` and `server-ssh` (security-checks.md section 18.3). Of a line only a port, an address, the first word of a program's
//! name and the values of a fixed list of sshd options are taken.

use std::collections::BTreeMap;
use std::net::IpAddr;

use super::host_tools::TOOLS;
use super::server_judged::{word, Hit, Judged};
use super::server_rows::{Rows, Said};
use crate::web::guard::address_blocked;

/// Databases, caches, queues and admin interfaces: none belongs on an address anyone can reach.
pub const PRIVATE_PORTS: [u16; 14] = [1433, 2375, 2379, 3306, 5432, 5601, 5672, 6379, 9042, 9092, 9200, 11211, 15672, 27017];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socket {
    pub protocol: &'static str,
    /// `*`, or an address as it was parsed.
    pub address: String,
    pub port: u16,
    pub program: Option<String>,
}

impl Socket {
    /// Every address, or one anyone on the internet can name.
    pub fn outside(&self) -> bool {
        match self.address.parse::<IpAddr>() {
            Ok(ip) => ip.is_unspecified() || !address_blocked(ip),
            Err(_) => self.address == "*",
        }
    }
}

/// A line of `ss -H -tlnup`.
pub fn socket(line: &str) -> Option<Socket> {
    let mut fields = line.split_whitespace();
    let protocol = match fields.next()? {
        "tcp" => "tcp",
        "udp" => "udp",
        _ => return None,
    };
    let (address, port) = fields.nth(3)?.rsplit_once(':')?;
    let port = port.parse().ok()?;
    let address = address.split('%').next()?.trim_start_matches('[').trim_end_matches(']');
    let address = if address == "*" { "*".to_string() } else { address.parse::<IpAddr>().ok()?.to_string() };
    let program = line.split_once("users:((\"").and_then(|(_, rest)| rest.split('"').next()).and_then(|name| word(name, "._+-:()"));
    Some(Socket { protocol, address, port, program })
}

/// One finding per protocol and port that is reachable from outside.
pub fn exposed(sockets: &[Socket]) -> Vec<Hit> {
    let mut by: BTreeMap<(&str, u16), &Socket> = BTreeMap::new();
    for s in sockets.iter().filter(|s| s.outside()) {
        by.entry((s.protocol, s.port)).or_insert(s);
    }
    by.into_values()
        .map(|s| {
            let private = PRIVATE_PORTS.contains(&s.port);
            let program = s.program.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
            Hit {
                part: "listen",
                severity: if private { "high" } else { "info" },
                title: if private { "A database, cache, queue or admin port listens for everyone" } else { "A port listens for everyone" },
                key: format!("{}/{}", s.protocol, s.port),
                place: format!("{} port {} on {}{program}", s.protocol, s.port, s.address),
                caveat: "A firewall on the server or at the provider may still block it: this was read from the inside.",
                fix: if private { "Make the service listen on 127.0.0.1 or a private address only, or block the port in the firewall." } else { "Check that this service is meant to be reachable from outside." },
            }
        })
        .collect()
}

/// The defaults of a known attack tool (section 19.7 H8): both its ports listen on loopback.
fn tools_listening(sockets: &[Socket]) -> Vec<Hit> {
    let local = |port: u16| sockets.iter().any(|s| s.protocol == "tcp" && s.port == port && s.address.parse::<IpAddr>().is_ok_and(|ip| ip.to_canonical().is_loopback()));
    TOOLS
        .iter()
        .filter(|t| t.ports.iter().all(|p| local(*p)))
        .map(|t| Hit {
            part: "listen",
            severity: "medium",
            title: "Two local ports match the defaults of a known attack tool",
            key: format!("tool:{}", t.name),
            place: format!("tcp ports {} and {} on loopback ({})", t.ports[0], t.ports[1], t.name),
            caveat: "These are defaults anyone can change, and other programs use the same port: a lead, not proof.",
            fix: "Look which programs listen there (`sudo ss -tlnp`). If you did not put them there, treat the server as taken over.",
        })
        .collect()
}

pub fn listen(rows: &Rows) -> Judged {
    let (what, command) = ("what listens on the server", "sudo ss -tlnup");
    let mut out = Judged::default();
    let text = out.read(rows, "listen", "listen", what, command);
    let Some(text) = text else {
        if out.hits.is_empty() && rows.not_there("listen") {
            out.not_checked("listen", what, "ss is not installed", command);
        }
        return out;
    };
    let sockets: Vec<Socket> = text.lines().filter_map(socket).collect();
    // Lines that no rule understands are not a server with nothing open.
    if sockets.len() < text.lines().filter(|l| !l.trim().is_empty()).count() {
        out.not_checked("listen", what, "not every line was understood", command);
    }
    out.counts.push(format!("{} listening sockets, {} reachable from outside", sockets.len(), sockets.iter().filter(|s| s.outside()).count()));
    out.hits = exposed(&sockets);
    out.hits.extend(tools_listening(&sockets));
    out
}

/// The sshd options that are judged, by their names in lower case.
const OPTIONS: [&str; 10] = [
    "permitrootlogin", "passwordauthentication", "permitemptypasswords", "x11forwarding", "protocol", "kexalgorithms", "ciphers",
    "kbdinteractiveauthentication", "challengeresponseauthentication", "usepam",
];
/// The one include that is followed: the drop-in folder, as the distributions write it.
const DROP_INS: [&str; 2] = ["/etc/ssh/sshd_config.d/*.conf", "sshd_config.d/*.conf"];
const WEAK_KEX: [&str; 3] = ["diffie-hellman-group1-sha1", "diffie-hellman-group14-sha1", "diffie-hellman-group-exchange-sha1"];
const WEAK_CIPHERS: [&str; 9] = ["3des-cbc", "aes128-cbc", "aes192-cbc", "aes256-cbc", "blowfish-cbc", "cast128-cbc", "arcfour", "arcfour128", "arcfour256"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sshd {
    /// The value that counts of each option of `OPTIONS`.
    pub set: BTreeMap<&'static str, String>,
    pub match_skipped: bool,
    pub other_include: bool,
}

impl Sshd {
    /// The first value wins, as in sshd.
    fn take(&mut self, name: &str, value: &str) {
        // The old name of the same option: the first of the two counts.
        let name = if name.eq_ignore_ascii_case("challengeresponseauthentication") { "kbdinteractiveauthentication" } else { name };
        if let Some(option) = OPTIONS.iter().find(|o| o.eq_ignore_ascii_case(name)) {
            self.set.entry(option).or_insert_with(|| value.to_ascii_lowercase());
        }
    }
}

/// `keyword value`, `keyword=value`; quotes and a trailing comment are not part of the value.
fn setting(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (name, value) = line.split_once(|c: char| c.is_whitespace() || c == '=')?;
    let value = value.split(" #").next()?.trim().trim_start_matches('=').trim().trim_matches('"');
    Some((name, value))
}

/// The `Match` lines of the config files.
pub fn match_lines(text: &str) -> usize {
    text.lines().filter_map(|l| setting(l.split_once(':')?.1)).filter(|(name, _)| name.eq_ignore_ascii_case("match")).count()
}

/// The lines of `sshd -T`.
pub fn effective(text: &str) -> Sshd {
    let mut out = Sshd::default();
    text.lines().filter_map(setting).for_each(|(n, v)| out.take(n, v));
    out
}

/// The `file:line` answers of the config files: the main file in order, the files of `sshd_config.d` where it includes them. A `Match`
/// line ends what its file says for everyone.
pub fn configured(text: &str) -> Sshd {
    let mut main = Vec::new();
    let mut parts: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (file, line) in text.lines().filter_map(|l| l.split_once(':')) {
        match file.strip_prefix("/etc/ssh/sshd_config.d/") {
            Some(name) => parts.entry(name).or_default().push(line),
            None if file == "/etc/ssh/sshd_config" => main.push(line),
            None => {}
        }
    }
    let mut out = Sshd::default();
    let mut included = false;
    for line in main {
        let Some((name, value)) = setting(line) else { continue };
        if name.eq_ignore_ascii_case("match") {
            out.match_skipped = true;
            break;
        }
        if !name.eq_ignore_ascii_case("include") {
            out.take(name, value);
            continue;
        }
        // Any other pattern beside or instead of the folder's is a file that is not read.
        out.other_include |= !DROP_INS.contains(&value);
        if value.split_whitespace().any(|v| DROP_INS.contains(&v.trim_matches('"'))) && !std::mem::replace(&mut included, true) {
            for lines in parts.values() {
                for (name, value) in lines.iter().filter_map(|l| setting(l)) {
                    if name.eq_ignore_ascii_case("match") {
                        out.match_skipped = true;
                        break;
                    }
                    out.other_include |= name.eq_ignore_ascii_case("include");
                    out.take(name, value);
                }
            }
        }
    }
    out
}

const FROM_COMMAND: &str = "As `sshd -T` reports it.";
const FROM_FILES: &str = "Read from the config files, not from the running service; Match blocks are not judged.";
const PAM_COMMAND: &str = "As `sshd -T` reports it. Whether a password is really taken this way depends on the PAM setup.";
const PAM_FILES: &str = "Read from the config files, not from the running service; Match blocks are not judged. Whether a password is taken this way depends on the PAM setup.";

fn hit(severity: &'static str, title: &'static str, key: &str, shown: &str, fix: &'static str) -> Hit {
    Hit { part: "sshd", severity, title, key: key.to_string(), place: format!("sshd: {shown}"), caveat: FROM_FILES, fix }
}

fn is_yes(sshd: &Sshd, option: &str) -> bool {
    sshd.set.get(option).is_some_and(|v| v == "yes")
}

pub fn root_login(s: &Sshd) -> Option<Hit> {
    is_yes(s, "permitrootlogin").then(|| hit("medium", "ssh lets root log in with a password", "permitrootlogin", "PermitRootLogin yes", "Set PermitRootLogin to no (or prohibit-password) and reload ssh."))
}

/// Not set means yes.
pub fn password_login(s: &Sshd) -> Option<Hit> {
    let shown = match s.set.get("passwordauthentication").map(String::as_str) {
        Some("yes") => "PasswordAuthentication yes",
        None => "PasswordAuthentication is not set, so it is yes",
        Some(_) => return None,
    };
    Some(hit("medium", "ssh takes passwords, so they can be guessed", "passwordauthentication", shown, "Log in with keys and set PasswordAuthentication no."))
}

/// Passwords switched off, and PAM asks for them anyway. Keyboard-interactive not set means yes.
pub fn keyboard_interactive(s: &Sshd) -> Option<Hit> {
    let off = s.set.get("passwordauthentication").is_some_and(|v| v == "no");
    let asks = s.set.get("kbdinteractiveauthentication").is_none_or(|v| v == "yes");
    (off && asks && is_yes(s, "usepam")).then(|| hit("medium", "passwords are still accepted through keyboard-interactive", "kbdinteractive", "PasswordAuthentication no, keyboard-interactive on, UsePAM yes", "Set KbdInteractiveAuthentication no, unless PAM asks there for something else than the password."))
}

pub fn empty_passwords(s: &Sshd) -> Option<Hit> {
    is_yes(s, "permitemptypasswords").then(|| hit("high", "ssh allows an empty password", "permitemptypasswords", "PermitEmptyPasswords yes", "Set PermitEmptyPasswords no."))
}

pub fn x11(s: &Sshd) -> Option<Hit> {
    is_yes(s, "x11forwarding").then(|| hit("low", "ssh forwards X11 windows", "x11forwarding", "X11Forwarding yes", "Set X11Forwarding no unless you use it."))
}

pub fn old_protocol(s: &Sshd) -> Option<Hit> {
    s.set.get("protocol").is_some_and(|v| v.split(',').any(|p| p.trim() == "1")).then(|| hit("high", "ssh allows the old protocol 1", "protocol", "Protocol 1", "Remove the Protocol line, or set it to 2."))
}

/// The names of `list` that the option's value holds; a value that starts with `-` only takes names away.
fn weak(s: &Sshd, option: &str, list: &[&'static str]) -> Vec<&'static str> {
    let Some(value) = s.set.get(option).filter(|v| !v.starts_with('-')) else { return Vec::new() };
    let named: Vec<&str> = value.trim_start_matches(['+', '^']).split(',').map(str::trim).collect();
    list.iter().copied().filter(|w| named.contains(w)).collect()
}

pub fn weak_kex(s: &Sshd) -> Option<Hit> {
    let found = weak(s, "kexalgorithms", &WEAK_KEX);
    (!found.is_empty()).then(|| hit("medium", "ssh allows a weak key exchange", "kexalgorithms", &format!("KexAlgorithms {}", found.join(", ")), "Take these names out of KexAlgorithms."))
}

pub fn weak_ciphers(s: &Sshd) -> Option<Hit> {
    let found = weak(s, "ciphers", &WEAK_CIPHERS);
    (!found.is_empty()).then(|| hit("medium", "ssh allows a weak cipher", "ciphers", &format!("Ciphers {}", found.join(", ")), "Take these names out of Ciphers."))
}

pub fn sshd(rows: &Rows) -> Judged {
    let (what, command) = ("the ssh settings", "sudo sshd -T");
    let mut out = Judged::default();
    let effective_text = match rows.said("sshd-t") {
        Said::Text(t) if !t.trim().is_empty() => Some(t),
        _ => None,
    };
    let (read, caveat) = match effective_text {
        Some(text) => {
            out.answer();
            out.counts.push("ssh settings as sshd reports them".into());
            // `sshd -T` answers for no user in particular: what a `Match` block changes is not in it.
            match rows.said("sshd-files") {
                Said::Text(files) if match_lines(files) > 0 => out.counts.push(format!("Match blocks not judged ({})", match_lines(files))),
                Said::NotChecked => out.counts.push("Match blocks not judged (their number is not known)".into()),
                _ => {}
            }
            (effective(text), FROM_COMMAND)
        }
        None => {
            // No file to judge is not a server set well: ssh answered, so settings are somewhere.
            if rows.not_there("sshd-files") {
                out.not_checked("sshd", what, "no ssh server settings found", command);
                return out;
            }
            let Some(text) = out.read(rows, "sshd-files", "sshd", what, command) else { return out };
            let read = configured(text);
            out.counts.push("ssh settings read from the config files".into());
            if read.match_skipped {
                out.counts.push("Match blocks not judged".into());
            }
            if read.other_include {
                out.not_checked("sshd", "other included config files", "not read", command);
            }
            (read, FROM_FILES)
        }
    };
    let rules = [root_login, password_login, keyboard_interactive, empty_passwords, x11, old_protocol, weak_kex, weak_ciphers];
    let with_pam = if caveat == FROM_COMMAND { PAM_COMMAND } else { PAM_FILES };
    out.hits = rules.iter().filter_map(|rule| rule(&read)).map(|h| Hit { caveat: if h.key == "kbdinteractive" { with_pam } else { caveat }, ..h }).collect();
    out
}
