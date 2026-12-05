//! What an upgrade would change, read from the root helper's simulation (priv-ops.md
//! section 6.3). The output is the package manager's text: untrusted. A line that is not
//! understood is kept, and when nothing could be read the summary says so and shows the
//! tool's own output. Samples in the tests are from documentation, not recorded.

use std::path::Path;
use std::time::{Duration, SystemTime};

use super::PackageManager;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgradable {
    pub name: String,
    pub from: String,
    pub to: String,
    pub security: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Simulation {
    pub packages: Vec<Upgradable>,
    pub held_back: Vec<String>,
    pub download: Option<String>,
    /// Nothing of the output could be read: show `raw` instead.
    pub unreadable: bool,
    pub raw: String,
}

fn indented_block(out: &str, head: impl Fn(&str) -> bool) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for l in out.lines() {
        if head(l.trim()) {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with(' ') && !l.trim().is_empty() {
                names.extend(l.split_whitespace().map(String::from));
            } else {
                inside = false;
            }
        }
    }
    names
}

/// `Inst openssl [3.0.13-0ubuntu3.4] (3.0.13-0ubuntu3.5 Ubuntu:24.04/noble-security [amd64])`.
fn apt_inst(l: &str) -> Option<Upgradable> {
    let rest = l.strip_prefix("Inst ")?;
    let name = rest.split_whitespace().next()?.to_string();
    let from = rest.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(v, _)| v.to_string()).unwrap_or_default();
    let paren = rest.split_once('(').map(|(_, r)| r).unwrap_or("");
    let to = paren.split_whitespace().next().unwrap_or("").to_string();
    Some(Upgradable { name, from, to, security: paren.contains("-security") })
}

pub fn parse(pm: PackageManager, out: &str, security_only: bool) -> Simulation {
    let mut s = Simulation { raw: out.to_string(), ..Default::default() };
    match pm {
        PackageManager::Apt => {
            s.packages = out.lines().filter_map(apt_inst).collect();
            s.held_back = indented_block(out, |t| t.starts_with("The following packages have been kept back"));
            s.download = out.lines().find_map(|l| l.strip_prefix("Need to get ")).map(|v| v.split(" of archives").next().unwrap_or(v).trim_end_matches('.').to_string());
            s.unreadable = s.packages.is_empty() && !out.lines().any(|l| l.contains(" upgraded, ") || l.starts_with("Calculating upgrade"));
        }
        PackageManager::Dnf => {
            let mut inside = false;
            for l in out.lines() {
                let t = l.trim();
                if t == "Upgrading:" {
                    inside = true;
                    continue;
                }
                if inside {
                    let cols: Vec<&str> = t.split_whitespace().collect();
                    if l.starts_with(' ') && cols.len() >= 4 && !t.starts_with("replacing") {
                        s.packages.push(Upgradable { name: cols[0].to_string(), from: String::new(), to: cols[2].to_string(), security: security_only });
                    } else if !l.starts_with(' ') || t.is_empty() {
                        inside = false;
                    }
                }
            }
            s.held_back = out.lines().skip_while(|l| !l.trim().starts_with("Skipping packages")).skip(1).take_while(|l| l.starts_with(' ') && !l.trim().is_empty()).filter_map(|l| l.split_whitespace().next().map(String::from)).collect();
            s.download = out.lines().find_map(|l| l.trim().strip_prefix("Total download size:").or_else(|| l.trim().strip_prefix("Total size of inbound packages is"))).map(|v| v.trim().trim_end_matches('.').to_string());
            s.unreadable = s.packages.is_empty() && !out.contains("Nothing to do") && !out.contains("Dependencies resolved");
        }
        PackageManager::Pacman => {
            s.packages = out
                .lines()
                .filter_map(|l| {
                    let mut w = l.split_whitespace();
                    match (w.next(), w.next(), w.next()) {
                        (Some(n), Some(v), None) if !n.starts_with(':') && !n.ends_with(':') => Some(Upgradable { name: n.into(), from: String::new(), to: v.into(), security: false }),
                        _ => None,
                    }
                })
                .collect();
            s.unreadable = s.packages.is_empty() && !out.trim().is_empty() && !out.contains("there is nothing to do");
        }
        PackageManager::Unknown => s.unreadable = true,
    }
    s
}

/// How long ago the package lists were refreshed (the folder's change time); None when not known.
pub fn lists_age(pm: PackageManager) -> Option<Duration> {
    let dirs: &[&str] = match pm {
        PackageManager::Apt => &["/var/lib/apt/lists"],
        PackageManager::Dnf => &["/var/cache/libdnf5", "/var/cache/dnf"],
        PackageManager::Pacman => &["/var/lib/pacman/sync"],
        PackageManager::Unknown => &[],
    };
    dirs.iter().filter_map(|d| std::fs::metadata(Path::new(d)).ok()?.modified().ok()).max().and_then(|t| SystemTime::now().duration_since(t).ok())
}

fn age_words(age: Duration) -> String {
    let h = age.as_secs() / 3600;
    match h {
        0 => format!("{} minutes ago", age.as_secs() / 60),
        1..=47 => format!("{h} hours ago"),
        _ => format!("{} days ago", h / 24),
    }
}

/// The one-line summary: the card's title and the spoken sentence ("upgrade 12 packages, 3 of them security updates").
pub fn headline(pm: PackageManager, s: &Simulation) -> String {
    if s.unreadable {
        return format!("upgrade the system's packages ({}); what would change could not be read", pm.name());
    }
    if s.packages.is_empty() {
        return format!("upgrade the system's packages ({}): nothing to upgrade", pm.name());
    }
    let n = s.packages.len();
    let sec = s.packages.iter().filter(|p| p.security).count();
    let mut out = format!("upgrade {n} package{}", if n == 1 { "" } else { "s" });
    if sec > 0 {
        out.push_str(&format!(", {sec} of them security update{}", if sec == 1 { "" } else { "s" }));
    }
    format!("{out} ({})", pm.name())
}

/// The card's body: the list (30 and "N more"), security marked, held back, the download, the lists' age.
pub fn card_text(pm: PackageManager, s: &Simulation, age: Option<Duration>) -> String {
    let mut out = String::new();
    if s.unreadable {
        out.push_str("could not be read: showing the tool's own output\n");
        out.push_str(crate::util::truncate_str(s.raw.trim(), 4000));
        out.push('\n');
    } else if s.packages.is_empty() {
        out.push_str("Nothing to upgrade.\n");
    } else {
        let sec = s.packages.iter().filter(|p| p.security).count();
        out.push_str(&format!("{} package{} to upgrade{}:\n", s.packages.len(), if s.packages.len() == 1 { "" } else { "s" }, if sec > 0 { format!(", {sec} security") } else { String::new() }));
        for p in s.packages.iter().take(30) {
            let ver = match (p.from.is_empty(), p.to.is_empty()) {
                (false, false) => format!(" {} -> {}", p.from, p.to),
                (true, false) => format!(" -> {}", p.to),
                _ => String::new(),
            };
            out.push_str(&format!("  {}{}{}\n", p.name, ver, if p.security { "  [security]" } else { "" }));
        }
        if s.packages.len() > 30 {
            out.push_str(&format!("  and {} more\n", s.packages.len() - 30));
        }
    }
    if !s.held_back.is_empty() {
        let more = if s.held_back.len() > 30 { format!(" and {} more", s.held_back.len() - 30) } else { String::new() };
        out.push_str(&format!("Held back (not upgraded, nothing is removed): {}{more}\n", s.held_back.iter().take(30).cloned().collect::<Vec<_>>().join(" ")));
    }
    if let Some(d) = &s.download {
        out.push_str(&format!("Download: {d}\n"));
    }
    match age {
        Some(a) if a > Duration::from_secs(24 * 3600) => out.push_str(&format!("The package lists were last refreshed {}: update first for the newest.\n", age_words(a))),
        Some(a) => out.push_str(&format!("The package lists were refreshed {}.\n", age_words(a))),
        None => {}
    }
    if pm == PackageManager::Pacman {
        out.push_str("pacman refreshes the lists first (-Syu): the real run may upgrade more than this list.\n");
    }
    out.push_str("Runs as ROOT; never removes a package. Asks every time.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From documentation, not recorded.
    const APT: &str = "NOTE: This is only a simulation!\nReading package lists...\nCalculating upgrade...\nThe following packages have been kept back:\n  linux-generic linux-headers-generic\nThe following packages will be upgraded:\n  htop openssl\n2 upgraded, 0 newly installed, 0 to remove and 2 not upgraded.\nInst openssl [3.0.13-0ubuntu3.4] (3.0.13-0ubuntu3.5 Ubuntu:24.04/noble-security [amd64])\nInst htop [3.3.0-3] (3.3.0-4 Ubuntu:24.04/noble-updates [amd64])\nConf openssl (3.0.13-0ubuntu3.5 Ubuntu:24.04/noble-security [amd64])\n";

    #[test]
    fn apt_simulation() {
        let s = parse(PackageManager::Apt, APT, false);
        assert_eq!(s.packages[0], Upgradable { name: "openssl".into(), from: "3.0.13-0ubuntu3.4".into(), to: "3.0.13-0ubuntu3.5".into(), security: true });
        assert!(!s.packages[1].security);
        assert_eq!(s.held_back, vec!["linux-generic", "linux-headers-generic"]);
        assert_eq!(headline(PackageManager::Apt, &s), "upgrade 2 packages, 1 of them security update (apt)");
        let card = card_text(PackageManager::Apt, &s, Some(Duration::from_secs(3 * 86400)));
        assert!(card.contains("openssl 3.0.13-0ubuntu3.4 -> 3.0.13-0ubuntu3.5  [security]"), "{card}");
        assert!(card.contains("Held back (not upgraded, nothing is removed): linux-generic linux-headers-generic"));
        assert!(card.contains("last refreshed 3 days ago: update first"));
        assert!(parse(PackageManager::Apt, "Need to get 1,234 kB of archives.\nInst a [1] (2 x [amd64])\n", false).download.as_deref() == Some("1,234 kB"));
    }

    #[test]
    fn many_are_cut_and_unreadable_output_is_shown() {
        let many: String = (0..45).map(|i| format!("Inst p{i} [1] (2 Ubuntu:24.04/noble-updates [amd64])\n")).collect();
        let card = card_text(PackageManager::Apt, &parse(PackageManager::Apt, &many, false), None);
        assert!(card.contains("45 packages to upgrade") && card.contains("and 15 more") && !card.contains("p31 "));
        let held: String = format!("Calculating upgrade...\nThe following packages have been kept back:\n  {}\n", (0..40).map(|i| format!("k{i}")).collect::<Vec<_>>().join(" "));
        let card = card_text(PackageManager::Apt, &parse(PackageManager::Apt, &held, false), None);
        assert!(card.contains("k29 and 10 more") && !card.contains("k30"), "held back is cut like the list: {card}");
        let odd = parse(PackageManager::Apt, "Something new in apt 9: <b>hi</b>\n", false);
        assert!(odd.unreadable);
        assert!(card_text(PackageManager::Apt, &odd, None).starts_with("could not be read: showing the tool's own output\nSomething new in apt 9"));
        assert!(headline(PackageManager::Apt, &odd).contains("could not be read"));
    }

    #[test]
    fn dnf_and_pacman_simulations() {
        let dnf = "Dependencies resolved.\n=====\n Package   Arch   Version   Repository   Size\n=====\nUpgrading:\n curl      x86_64 8.21.0-9.fc45  updates  300 k\n libcurl   x86_64 8.21.0-9.fc45  updates  350 k\n\nTransaction Summary\nTotal download size: 650 k\nOperation aborted.\n";
        let s = parse(PackageManager::Dnf, dnf, true);
        assert_eq!(s.packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["curl", "libcurl"]);
        assert!(s.packages.iter().all(|p| p.security), "a --security run marks them");
        assert_eq!(s.download.as_deref(), Some("650 k"));
        let p = parse(PackageManager::Pacman, "gpgme 2.3.1-1\nlibseccomp 2.6.2-1\n", false);
        assert_eq!(headline(PackageManager::Pacman, &p), "upgrade 2 packages (pacman)");
        assert!(card_text(PackageManager::Pacman, &p, None).contains("-Syu"));
    }
}
