//! What the output of the package manager says: the kind of a line, the packages removed, upgraded or held back (moved from upgrade.rs).

use crate::pkg::Pm;
use crate::system::RunOutput;

/// What one output line says about where the run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Prepare,
    Download,
    Install,
    /// Blank or indented (a list, a table row): changes nothing.
    Neutral,
    /// Not known: not safe to stop until a known download line comes.
    Unknown,
}

pub fn classify(pm: Pm, line: &str) -> Kind {
    let t = line.trim();
    let starts = |ps: &[&str]| ps.iter().any(|p| t.starts_with(p));
    match pm {
        Pm::Apt => {
            if starts(&["Preparing to unpack", "Unpacking ", "Setting up ", "Processing triggers", "Selecting previously", "(Reading database", "Removing ", "Running hooks", "Configuring "]) {
                Kind::Install
            } else if starts(&["Get:", "Hit:", "Ign:", "Err:", "Fetched "]) {
                Kind::Download
            } else if starts(&["Reading package lists", "Building dependency tree", "Reading state information", "Calculating upgrade", "The following ", "Need to get", "After this operation", "0 upgraded", "NOTE: This is only a simulation"]) || t.contains(" upgraded, ") {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
        // A rule of a table (dnf, pacman) says nothing.
        _ if !t.is_empty() && t.chars().all(|c| c == '=' || c == '-') => Kind::Neutral,
        Pm::Dnf => {
            let first = t.split_whitespace().next().unwrap_or("");
            let after_bracket = t.strip_prefix('[').and_then(|r| r.split_once("] ")).map(|(_, rest)| rest).unwrap_or("");
            let install_word = |w: &str| ["Preparing", "Upgrading", "Upgraded", "Cleanup", "Verifying", "Installing", "Erasing", "Obsoleting", "Removing", "Running"].contains(&w);
            if starts(&["Running transaction", "Running scriptlet", ">>> Running"]) || (t.contains(" : ") && install_word(first)) || ["Verify", "Prepare", "Upgrading", "Installing", "Removing", "Erasing", "Cleanup", "Running"].iter().any(|w| after_bracket.starts_with(w)) {
                Kind::Install
            } else if starts(&["Downloading Packages", "Total "]) || (t.starts_with('(') && t.contains("):")) || (t.starts_with('[') && t.contains('|')) {
                Kind::Download
            } else if starts(&["Last metadata expiration", "Dependencies resolved", "Transaction Summary", "Upgrade ", "Total download size", "Total size of inbound", "Updating and loading repositories", "Repositories loaded", "Package ", "Upgrading:", "Installing", "Is this ok", "Transaction Summary", "Nothing to do", "Metadata cache created", "Operation aborted"]) {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
        Pm::Pacman => {
            if starts(&["checking keys", "checking package integrity", "loading package files", "checking for file conflicts", "checking available disk space", ":: Processing package changes", ":: Running post-transaction hooks", ":: Running pre-transaction hooks"]) || t.contains(" upgrading ") || t.contains(" installing ") || t.starts_with("upgrading ") || t.starts_with("installing ") {
                Kind::Install
            } else if t.contains("downloading") || starts(&[":: Synchronizing package databases", ":: Retrieving packages"]) {
                Kind::Download
            } else if starts(&[":: Starting full system upgrade", "resolving dependencies", "looking for conflicting packages", "Packages (", "Total Download Size", "Total Installed Size", "Net Upgrade Size", ":: Proceed with installation", "there is nothing to do"]) {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
    }
}

/// Another package program holds the lock (priv-ops.md section 6.4).
pub fn lock_line(line: &str) -> bool {
    ["Could not get lock", "Unable to acquire the dpkg frontend lock", "Unable to lock directory", "Waiting for process with pid", "Failed to obtain rpm transaction lock", "unable to lock database", "could not lock database"].iter().any(|m| line.contains(m))
}

/// dnf would remove packages: the sections that list removals (priv-ops.md section 6.1).
pub fn removals(pm: Pm, sim: &str) -> Vec<String> {
    if pm != Pm::Dnf {
        return Vec::new();
    }
    let heads = ["Removing:", "Removing dependent packages:", "Removing unused dependencies:", "Erasing:", "Obsoleting:"];
    let mut out = Vec::new();
    let mut inside = false;
    for l in sim.lines() {
        let t = l.trim();
        if heads.contains(&t) {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with(' ') && !t.is_empty() && !t.starts_with("replacing") {
                out.extend(t.split_whitespace().next().map(String::from));
            } else {
                inside = false;
            }
        }
    }
    out
}

/// The names the simulation would upgrade (for `after`).
pub fn upgraded_names(pm: Pm, sim: &str) -> Vec<String> {
    match pm {
        Pm::Apt => sim.lines().filter_map(|l| l.strip_prefix("Inst ")).filter_map(|l| l.split_whitespace().next().map(String::from)).collect(),
        Pm::Pacman => sim.lines().filter(|l| !l.starts_with(':') && l.split_whitespace().count() == 2).filter_map(|l| l.split_whitespace().next().map(String::from)).collect(),
        Pm::Dnf => {
            let mut out = Vec::new();
            let mut inside = false;
            for l in sim.lines() {
                let t = l.trim();
                if t == "Upgrading:" || t == "Installing:" || t == "Installing dependencies:" || t == "Installing weak dependencies:" {
                    inside = true;
                    continue;
                }
                if inside {
                    if l.starts_with(' ') && t.split_whitespace().count() >= 4 && !t.starts_with("replacing") {
                        out.extend(t.split_whitespace().next().map(String::from));
                    } else if !l.starts_with(' ') || t.is_empty() {
                        inside = false;
                    }
                }
            }
            out
        }
    }
}

/// apt's kept-back list: the indented names after "The following packages have been kept back:".
pub fn held_back(pm: Pm, sim: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in sim.lines() {
        let t = l.trim();
        if (pm == Pm::Apt && t.starts_with("The following packages have been kept back")) || (pm == Pm::Dnf && (t.starts_with("Skipping packages") || t.starts_with("Skipping packages with"))) {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with(' ') && !t.is_empty() {
                out.extend(if pm == Pm::Apt { t.split_whitespace().map(String::from).collect::<Vec<_>>() } else { t.split_whitespace().next().map(String::from).into_iter().collect() });
            } else {
                inside = false;
            }
        }
    }
    out
}

pub(super) fn simulation_failed(pm: Pm, sim: &RunOutput) -> bool {
    let text = format!("{}\n{}", sim.stdout, sim.stderr);
    sim.timed_out
        || match pm {
            Pm::Apt => !sim.ok(),
            Pm::Dnf => ["Error:", "Problem:", "Failed to resolve"].iter().any(|m| text.contains(m)),
            Pm::Pacman => text.lines().any(|l| l.starts_with("error:")) || sim.exit.is_some_and(|c| c != 0),
        }
}

pub(super) fn nothing_to_upgrade(pm: Pm, sim: &str) -> bool {
    upgraded_names(pm, sim).is_empty() && (pm != Pm::Pacman || !sim.lines().any(|l| l.split_whitespace().count() == 2))
}
