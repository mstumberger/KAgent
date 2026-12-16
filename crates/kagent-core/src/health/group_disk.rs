//! The disk causes of the explain step (docs/specs/health.md section 3).

use super::group::{removable_dumps, MB};
use super::model::*;
use super::parse::human;
use super::rootcmds;

fn ev(command: &str, count: Option<u64>, note: impl Into<String>) -> Evidence {
    Evidence { command: command.into(), count, note: note.into() }
}

#[allow(clippy::too_many_arguments)]
fn cause(id: &str, title: String, count: u64, bytes: u64, summary: String, evidence: Vec<Evidence>, items: Vec<String>, actions: Vec<Action>) -> Cause {
    Cause { id: id.into(), title, area: "disk".into(), count, bytes, confidence: Confidence::High, summary, evidence, items, actions }
}

pub fn disk_causes(f: &Facts, env: &Env) -> Vec<Cause> {
    let mut out = Vec::new();
    if let Some(rows) = f.crash_reports.get().filter(|r| !r.is_empty()) {
        let bytes: u64 = rows.iter().map(|r| r.bytes).sum();
        let free = removable_dumps(rows, env.uid, env.now, &[]);
        let mut actions = vec![];
        if !free.is_empty() {
            actions.push(Action::NoRoot { what: format!("Move {} crash reports of yours older than 7 days ({}) to the trash. Newer ones stay unless you name them.", free.len(), human(free.iter().map(|r| r.bytes).sum())), reversible: true });
        }
        if free.len() < rows.len() {
            actions.push(Action::OwnerCommand { commands: rootcmds::crash_report_cmds() });
        }
        out.push(cause(
            "disk:crash-reports",
            format!("{} crash reports", rows.len()),
            rows.len() as u64,
            bytes,
            format!("{} crash reports in {} take {}; {} can be moved to the trash without root.", rows.len(), env.crash_dir.display(), human(bytes), free.len()),
            vec![ev(&f.crash_reports.command, Some(rows.len() as u64), format!("{} are yours and older than 7 days", free.len()))],
            rows.iter().take(8).map(|r| format!("{} {}", r.path.display(), human(r.bytes))).collect(),
            actions,
        ));
    }
    if let Some(b) = f.journal_bytes.get().filter(|b| **b >= 500 * MB) {
        out.push(cause("disk:journal", format!("Journals take {}", human(*b)), 1, *b, format!("The systemd journals take {}; 500 MB keeps weeks of history.", human(*b)), vec![ev(&f.journal_bytes.command, None, human(*b))], vec![], vec![Action::OwnerCommand { commands: rootcmds::journal_cmds() }]));
    }
    if let Some(c) = f.pkg_cache.get().filter(|c| c.bytes >= 500 * MB) {
        out.push(cause("disk:pkgcache", format!("Package cache {}", human(c.bytes)), 1, c.bytes, format!("{} holds {} of downloaded packages.", c.path.display(), human(c.bytes)), vec![ev(&f.pkg_cache.command, None, human(c.bytes))], vec![], vec![Action::OwnerCommand { commands: rootcmds::pkgcache_cmds(c.manager) }]));
    }
    if let Some(rows) = f.containers.get() {
        let rec: u64 = rows.iter().filter(|r| r.kind == "Build Cache" || r.kind == "Images").map(|r| r.reclaimable).sum();
        if rec >= 200 * MB {
            let tool = rows.first().map(|r| r.tool.clone()).unwrap_or_default();
            let mut e: Vec<Evidence> = rows.iter().map(|r| ev(&f.containers.command, None, format!("{}: {} in all, {} reclaimable", r.kind, human(r.size), human(r.reclaimable)))).collect();
            e.push(ev(&f.containers.command, None, "volumes are never touched and never named in a command"));
            out.push(cause(
                "disk:containers",
                format!("{} reclaimable in {tool}", human(rec)),
                rows.len() as u64,
                rec,
                format!("{tool} images and build cache could free {}. Only the build cache and dangling images are offered, as commands for you: KAgent does not run them.", human(rec)),
                e,
                vec![],
                vec![Action::OwnerCommand { commands: rootcmds::container_cmds(&tool) }],
            ));
        }
    }
    if let Some(rows) = f.flatpak.get().filter(|r| !r.is_empty()) {
        let bytes: u64 = rows.iter().map(|r| r.bytes).sum();
        let user = rows.iter().filter(|r| r.detail == "user").count();
        out.push(cause(
            "disk:flatpak",
            format!("{} unused flatpak runtimes ({})", rows.len(), human(bytes)),
            rows.len() as u64,
            bytes,
            format!("{} flatpak runtimes that no installed app uses take about {}. They are candidates: flatpak decides when the command runs. Commands for you below: KAgent does not run them.", rows.len(), human(bytes)),
            vec![ev(&f.flatpak.command, Some(rows.len() as u64), format!("{} system, {user} user; sizes as flatpak lists them", rows.len() - user))],
            rows.iter().take(8).map(|r| format!("{} ({}) {}", r.name, r.detail, human(r.bytes))).collect(),
            vec![Action::OwnerCommand { commands: rootcmds::flatpak_cmds(rows) }],
        ));
    }
    if let Some(rows) = f.snap.get().filter(|r| !r.is_empty()) {
        let bytes: u64 = rows.iter().map(|r| r.bytes).sum();
        out.push(cause(
            "disk:snap",
            format!("{} old snap revisions ({})", rows.len(), human(bytes)),
            rows.len() as u64,
            bytes,
            format!("{} disabled snap revisions (older versions snapd keeps) take {}. Commands for you below: KAgent does not run them.", rows.len(), human(bytes)),
            vec![ev(&f.snap.command, Some(rows.len() as u64), format!("{} in {}", human(bytes), super::leftovers::SNAP_DIR))],
            rows.iter().take(8).map(|r| format!("{} revision {} {}", r.name, r.detail, human(r.bytes))).collect(),
            vec![Action::OwnerCommand { commands: rootcmds::snap_cmds(rows) }],
        ));
    }
    if let Some(rows) = f.kernels.get().filter(|r| !r.is_empty()) {
        let bytes: u64 = rows.iter().map(|r| r.bytes).sum();
        out.push(cause(
            "disk:kernels",
            format!("{} old kernels ({})", rows.len(), human(bytes)),
            rows.len() as u64,
            bytes,
            format!("{} installed kernels other than the running one and the newest take {}. Commands for you below: KAgent does not run them, and it never lists the running or the newest kernel.", rows.len(), human(bytes)),
            vec![ev(&f.kernels.command, Some(rows.len() as u64), format!("{} in all; the running kernel and the newest are kept", human(bytes)))],
            rows.iter().take(8).map(|r| format!("{} {}", r.name, human(r.bytes))).collect(),
            vec![Action::OwnerCommand { commands: rootcmds::kernel_cmds(env.pm, rows) }],
        ));
    }
    if let Some(rows) = f.caches.get() {
        let big: Vec<&SizedPath> = rows.iter().filter(|r| r.bytes > 0).collect();
        let bytes: u64 = big.iter().map(|r| r.bytes).sum();
        if bytes >= 200 * MB {
            out.push(cause(
                "disk:caches",
                format!("Known caches {}", human(bytes)),
                big.len() as u64,
                bytes,
                format!("{} known caches under your home take {}; programs make them again.", big.len(), human(bytes)),
                vec![ev(&f.caches.command, Some(big.len() as u64), human(bytes))],
                big.iter().map(|r| format!("{} {}", r.path.display(), human(r.bytes))).collect(),
                vec![Action::NoRoot { what: format!("Move {} cache folders ({}) to the trash. The space comes back when the trash is emptied.", big.len(), human(bytes)), reversible: true }],
            ));
        }
    }
    if let Some(b) = f.trash.get().filter(|b| **b >= 500 * MB) {
        out.push(cause("disk:trash", format!("Trash holds {}", human(*b)), 1, *b, format!("The trash holds {}.", human(*b)), vec![ev(&f.trash.command, None, human(*b))], vec![], vec![Action::OwnerCommand { commands: rootcmds::trash_cmd() }]));
    }
    if let Some((rows, partial)) = f.home_big.get() {
        let top: Vec<&SizedPath> = rows.iter().filter(|r| r.bytes >= 1_000 * MB).take(8).collect();
        if !top.is_empty() {
            let bytes = top.iter().map(|r| r.bytes).sum();
            out.push(Cause {
                confidence: Confidence::Low,
                ..cause(
                    "disk:home",
                    format!("{} big folders under the home", top.len()),
                    top.len() as u64,
                    bytes,
                    format!("The largest folders under your home: {}.{}", top.iter().take(3).map(|r| format!("{} {}", r.path.display(), human(r.bytes))).collect::<Vec<_>>().join(", "), if *partial { " The time limit cut the walk: these are lower bounds." } else { "" }),
                    vec![ev(&f.home_big.command, Some(top.len() as u64), if *partial { "partial: time limit" } else { "complete" }.to_string())],
                    top.iter().map(|r| format!("{} {}", r.path.display(), human(r.bytes))).collect(),
                    vec![Action::NotFixable { reason: "Only you know what to keep: KAgent never removes anything under the home that is not a known cache.".into() }],
                )
            });
        }
    }
    out
}
