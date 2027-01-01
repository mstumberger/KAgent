//! `server-updates` and `server-services` (security-checks.md section 18.3): what the server already knows about updates (no list is
//! refreshed), failed units, the firewall as far as it can be seen, and container ports.

use super::server_judged::{word, Hit, Judged};
use super::server_net::PRIVATE_PORTS;
use super::server_rows::{Rows, Said};

const DAY: i64 = 86_400;
/// Package lists older than this say little about what waits.
pub const LISTS_OLD_DAYS: i64 = 14;
/// Findings of one kind that are written out.
const LISTED: usize = 50;

fn hit(part: &'static str, severity: &'static str, title: &'static str, key: &str, place: String, fix: &'static str) -> Hit {
    let caveat = "Read from what the server itself reports.";
    Hit { part, severity, title, key: key.to_string(), place, caveat, fix }
}

/// The `Inst` lines of a simulated upgrade that come from a security source.
pub fn apt_security(text: &str) -> usize {
    text.lines().filter(|l| l.starts_with("Inst ") && l.split_once('(').is_some_and(|(_, from)| from.contains("-security") || from.contains("Debian-Security"))).count()
}

/// The lines of `updateinfo list --security` that name a package.
pub fn dnf_security(text: &str) -> usize {
    let package = |w: &str| [".x86_64", ".noarch", ".aarch64", ".i686", ".armv7hl", ".ppc64le", ".s390x"].iter().any(|a| w.ends_with(a));
    text.lines().filter(|l| l.split_whitespace().any(package)).count()
}

pub fn waiting(count: usize) -> Option<Hit> {
    (count > 0).then(|| hit("updates", "medium", "Security updates are waiting", "security", format!("{count} security updates wait to be installed"), "Install the updates on the server."))
}

/// The version that runs and the newest one installed, when both are told as versions.
fn kernels(text: &str) -> Option<(String, String)> {
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)).and_then(|v| word(v, "._+-~")).filter(|v| v.starts_with(|c: char| c.is_ascii_digit()));
    field("running ").zip(field("newest "))
}

/// The numbers of a version, in order: what makes one kernel newer than another.
fn numbers(version: &str) -> Vec<u64> {
    version.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(|n| n.parse().unwrap_or(u64::MAX)).collect()
}

/// A marker of the system, or a kernel newer than the one that runs.
pub fn restart(text: &str) -> Option<Hit> {
    let marked = text.lines().any(|l| l == "required");
    let newer = kernels(text).filter(|(running, newest)| numbers(newest) > numbers(running));
    let place = match (marked, newer) {
        (true, _) => "the system says a restart is needed".to_string(),
        (false, Some((running, newest))) => format!("kernel {running} runs, {newest} is installed"),
        (false, None) => return None,
    };
    Some(hit("reboot", "low", "A restart is waiting", "restart", place, "Restart the server when it suits you."))
}

/// The newest of the times the list folders changed.
pub fn old_lists(text: &str, now: i64) -> Option<Hit> {
    let newest = text.lines().filter_map(|l| l.trim().parse::<i64>().ok()).max()?;
    let days = (now - newest) / DAY;
    (days > LISTS_OLD_DAYS).then(|| hit("lists", "low", "The package lists are old", "lists", format!("the package lists are {days} days old"), "Refresh the lists on the server, then look for updates again."))
}

pub fn updates(rows: &Rows, now: i64) -> Judged {
    let mut out = Judged::default();
    let managers = [("apt", "sudo apt-get -s upgrade", apt_security as fn(&str) -> usize), ("dnf", "sudo dnf updateinfo list --security", dnf_security)];
    let mut known = false;
    for (row, command, count) in managers {
        match out.read(rows, row, "updates", "pending security updates", command) {
            Some(text) => {
                known = true;
                let count = count(text);
                out.counts.push(format!("{count} security updates wait ({row})"));
                out.hits.extend(waiting(count));
            }
            None => known |= !rows.not_there(row),
        }
    }
    if rows.said("pacman") == Said::Text("") {
        known = true;
        out.not_checked("updates", "security updates", "pacman has no list of them", "pacman -Qu");
    }
    if !known {
        out.not_checked("updates", "pending security updates", "no known package manager", "apt-get -s upgrade");
    }
    if let Some(text) = out.read(rows, "reboot", "reboot", "whether a restart waits", "ls /var/run/reboot-required /lib/modules") {
        let found = restart(text);
        if found.is_none() && kernels(text).is_none() {
            out.not_checked("reboot", "whether a restart waits", "the kernel versions were not told", "ls /var/run/reboot-required /lib/modules");
        }
        out.hits.extend(found);
    }
    let what = "how old the package lists are";
    let command = "ls -ld /var/lib/apt/lists /var/cache/dnf /var/lib/pacman/sync";
    if let Some(text) = out.read(rows, "lists", "lists", what, command) {
        if text.lines().any(|l| l.trim().parse::<i64>().is_ok()) {
            out.hits.extend(old_lists(text, now));
        } else {
            out.not_checked("lists", what, "not found", command);
        }
    }
    out
}

const UNIT_ENDS: [&str; 6] = [".service", ".socket", ".mount", ".timer", ".target", ".path"];

/// The names of the failed units: the first word of a line, when it is a unit's name.
pub fn failed_units(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| word(l, "@._:\\-")).filter(|n| UNIT_ENDS.iter().any(|e| n.ends_with(e))).collect()
}

pub fn unit_failed(name: &str) -> Hit {
    hit("units", "low", "A service has failed", name, format!("the unit {name} has failed"), "Look at why with `systemctl status`, or switch the unit off.")
}

/// The services the row `firewall-units` asks about.
const FIREWALLS: usize = 3;

/// What the three reads said of a firewall: `units` is the answer of `is-active ufw nftables firewalld`.
pub fn no_firewall(units: &str, ufw: Option<&str>, nft: Option<&str>) -> Option<Hit> {
    let active: Vec<bool> = units.lines().map(|l| l.trim() == "active").collect();
    let unit = |i: usize| active.get(i) == Some(&true);
    // What `ufw status` says counts over its unit, which also is active with the firewall off.
    let ufw_on = match ufw.map(str::trim) {
        Some("Status: active") => true,
        Some("Status: inactive") => false,
        _ => unit(0),
    };
    let nft_rules = nft.and_then(|n| n.trim().parse::<u32>().ok()).is_some_and(|n| n > 0);
    (!ufw_on && !unit(1) && !unit(2) && !nft_rules).then(|| {
        hit("firewall", "medium", "No firewall is seen to be active", "firewall", "none of ufw, nftables and firewalld is seen to filter".into(), "Switch a firewall on, or check that the provider's firewall covers this server.")
    })
}

/// `80` or `5671-5672`.
fn range(text: &str) -> Option<(u16, u16)> {
    let (from, to) = text.split_once('-').unwrap_or((text, text));
    let (from, to) = (from.parse::<u16>().ok()?, to.parse::<u16>().ok()?);
    (from <= to).then_some((from, to))
}

/// The private ports one entry of the port list opens on every address; `None` when the entry is not understood.
fn open_ports(entry: &str) -> Option<Vec<u16>> {
    let Some((host, inside)) = entry.split_once("->") else {
        // A port the image names and nothing publishes.
        return range(entry.split_once('/')?.0).map(|_| Vec::new());
    };
    let (address, port) = host.rsplit_once(':')?;
    let (host_from, host_to) = range(port)?;
    let (from, to) = range(inside.split_once('/')?.0)?;
    if to - from != host_to - host_from {
        return None;
    }
    if !["0.0.0.0", "::", "[::]"].contains(&address) {
        return Some(Vec::new());
    }
    // Every port of the range: the private one may be the published number or the one inside the container.
    Some(PRIVATE_PORTS.iter().flat_map(|p| [(host_from..=host_to).contains(p).then_some(*p), (from..=to).contains(p).then(|| host_from + (p - from))]).flatten().collect())
}

/// `name<TAB>ports` of `docker ps`: the ports of the private list that are published on every address, and whether every line was
/// understood.
pub fn published(text: &str) -> (Vec<Hit>, bool) {
    let mut out: Vec<Hit> = Vec::new();
    let mut understood = true;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Some((name, ports)) = line.split_once('\t').and_then(|(name, ports)| Some((word(name, "_.-")?, ports))) else {
            understood = false;
            continue;
        };
        for one in ports.split(", ").filter(|p| !p.is_empty()) {
            let Some(open) = open_ports(one) else {
                understood = false;
                continue;
            };
            for port in open {
                let key = format!("{name}/{port}");
                if out.iter().all(|h| h.key != key) {
                    out.push(hit("containers", "high", "A container publishes a private port to everyone", &key, format!("container {name} publishes port {port} on every address"), "Publish it on 127.0.0.1 only, or not at all."));
                }
            }
        }
    }
    (out, understood)
}

pub fn services(rows: &Rows) -> Judged {
    let mut out = Judged::default();
    let (what, command) = ("failed services", "systemctl --failed");
    if let Some(text) = out.read(rows, "units", "units", what, command) {
        let failed = failed_units(text);
        out.counts.push(format!("{} failed units", failed.len()));
        out.hits.extend(failed.iter().take(LISTED).map(|n| unit_failed(n)));
        if failed.len() > LISTED {
            out.cut("units", what, command);
        }
    } else if rows.not_there("units") {
        out.not_checked("units", what, "no systemd", command);
    }
    let units = out.read(rows, "firewall-units", "firewall", "the firewall services", "systemctl is-active ufw nftables firewalld");
    let ufw = out.read(rows, "ufw", "firewall", "the ufw rules", "sudo ufw status");
    let nft = out.read(rows, "nft", "firewall", "the nftables rules", "sudo nft list ruleset");
    // "None seen" is said only when every read that could see one answered. `ufw` and `nft` answering root only (77) is the usual
    // case for another login and leaves the services to tell; any other failure does not.
    let blind = ["ufw", "nft"].iter().any(|row| rows.said(row) == Said::NotChecked && rows.status(row) != Some(77));
    if let Some(units) = units {
        if units.lines().count() < FIREWALLS {
            out.not_checked("firewall", "the firewall services", "not every service answered", "systemctl is-active ufw nftables firewalld");
        } else if !blind {
            out.hits.extend(no_firewall(units, ufw, nft));
        }
    }
    if let Some(text) = out.read(rows, "docker", "containers", "containers and their ports", "sudo docker ps") {
        out.counts.push(format!("{} containers", text.lines().filter(|l| !l.trim().is_empty()).count()));
        let (found, understood) = published(text);
        if !understood {
            out.not_checked("containers", "containers and their ports", "not every line was understood", "sudo docker ps");
        }
        if found.len() > LISTED {
            out.cut("containers", "containers and their ports", "sudo docker ps");
        }
        out.hits.extend(found.into_iter().take(LISTED));
    }
    out
}
