//! Flatpak and snap leftovers (docs/specs/health.md section 2, `disk:flatpak` and `disk:snap`). Read-only: only
//! the listing commands run, through the `Runner`; nothing here removes anything.

use std::path::Path;

use super::collect::{Ran, Runner};
use super::model::*;
use super::parse::parse_size;

/// Where snapd keeps the `<name>_<rev>.snap` files (only their size is read).
pub const SNAP_DIR: &str = "/var/lib/snapd/snaps";

/// Runtimes that every app of a kind may use through the app's own metadata: never listed as unused.
const NEVER_UNUSED: &[&str] = &["org.gtk.Gtk3theme.", "org.kde.KStyle.", "org.kde.PlatformTheme.", "org.kde.WaylandDecoration.", "org.freedesktop.Platform.Icontheme.", "org.gtk.Gtk4theme."];

/// A runtime an app names: `(id, branch)` of `org.gnome.Platform/x86_64/47`.
pub type RuntimeRef = (String, String);

/// A runtime of `flatpak list --runtime`.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatRuntime {
    pub id: String,
    pub branch: String,
    pub bytes: u64,
    pub installation: String,
}

/// GLib's size text: `341.3 MB`, `12.3 kB`, `512 bytes`.
fn flatpak_size(t: &str) -> Option<u64> {
    let t = t.trim();
    match t.strip_suffix("bytes") {
        Some(n) => n.trim().parse().ok(),
        None => parse_size(t),
    }
}

/// `flatpak list --app --columns=application,runtime,installation` (tab separated): the runtime each app uses.
pub fn parse_flatpak_apps(out: &str) -> Vec<RuntimeRef> {
    out.lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            let (_app, rt) = (c.next()?, c.next()?);
            let mut p = rt.trim().split('/');
            let id = p.next().filter(|i| i.contains('.'))?;
            let _arch = p.next()?;
            Some((id.to_string(), p.next()?.to_string()))
        })
        .collect()
}

/// `flatpak list --runtime --columns=application,branch,size,installation` (tab separated; a header row is skipped).
pub fn parse_flatpak_runtimes(out: &str) -> Vec<FlatRuntime> {
    out.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').map(str::trim).collect();
            if c.len() < 4 || !c[0].contains('.') {
                return None;
            }
            Some(FlatRuntime { id: c[0].to_string(), branch: c[1].to_string(), bytes: flatpak_size(c[2])?, installation: c[3].to_string() })
        })
        .collect()
}

/// The runtimes no app uses: not the runtime of an app, not an extension of one (its id starts with the used id and a
/// dot, its branch with the used branch), not a theme. A candidate list: `flatpak uninstall --unused` decides.
pub fn unused_runtimes(apps: &[RuntimeRef], runtimes: &[FlatRuntime]) -> Vec<Leftover> {
    let used = |r: &FlatRuntime| {
        NEVER_UNUSED.iter().any(|p| r.id.starts_with(p)) || apps.iter().any(|(id, br)| (r.id == *id && r.branch == *br) || (r.id.starts_with(&format!("{id}.")) && r.branch.starts_with(br.as_str())))
    };
    runtimes.iter().filter(|r| !used(r)).map(|r| Leftover { name: format!("{}//{}", r.id, r.branch), detail: r.installation.clone(), bytes: r.bytes }).collect()
}

pub async fn collect_flatpak(r: &dyn Runner) -> Probe<Vec<Leftover>> {
    let cmd = "flatpak list --runtime";
    let apps_ran = r.run(&["flatpak", "list", "--app", "--columns=application,runtime,installation"]).await;
    let apps = match apps_ran {
        Ran::Missing(p) => return Probe::na(cmd, format!("{p} is not installed")),
        Ran::Failed { text, .. } => return Probe::na(cmd, format!("the command failed: {}", text.lines().find(|l| !l.trim().is_empty()).unwrap_or("no output").chars().take(160).collect::<String>())),
        Ran::Out(o) => parse_flatpak_apps(&o),
    };
    match r.run(&["flatpak", "list", "--runtime", "--columns=application,branch,size,installation"]).await {
        Ran::Missing(p) => Probe::na(cmd, format!("{p} is not installed")),
        Ran::Failed { text, .. } => Probe::na(cmd, format!("the command failed: {}", text.lines().find(|l| !l.trim().is_empty()).unwrap_or("no output").chars().take(160).collect::<String>())),
        Ran::Out(o) => Probe::ok(cmd, unused_runtimes(&apps, &parse_flatpak_runtimes(&o))),
    }
}

/// `snap list --all`: `(name, revision)` of each row whose Notes say `disabled` (a superseded revision).
pub fn parse_snap_disabled(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() < 6 || t[0] == "Name" {
                return None;
            }
            t.last()?.split(',').any(|n| n == "disabled").then(|| (t[0].to_string(), t[2].to_string()))
        })
        .collect()
}

/// Disabled snap revisions with the size of their `.snap` file in `dir` (0 when it cannot be read).
pub async fn collect_snap(r: &dyn Runner, dir: &Path) -> Probe<Vec<Leftover>> {
    let cmd = "snap list --all";
    match r.run(&["snap", "list", "--all"]).await {
        Ran::Missing(p) => Probe::na(cmd, format!("{p} is not installed")),
        Ran::Failed { text, .. } => Probe::na(cmd, format!("the command failed: {}", text.lines().find(|l| !l.trim().is_empty()).unwrap_or("no output").chars().take(160).collect::<String>())),
        Ran::Out(o) => {
            let rows = parse_snap_disabled(&o)
                .into_iter()
                .map(|(name, rev)| {
                    let bytes = std::fs::metadata(dir.join(format!("{name}_{rev}.snap"))).map(|m| m.len()).unwrap_or(0);
                    Leftover { name, detail: rev, bytes }
                })
                .collect();
            Probe::ok(cmd, rows)
        }
    }
}
