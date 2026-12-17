//! The explain step: findings grouped by cause (docs/specs/health.md section 3).

use std::collections::BTreeMap;

use chrono::TimeZone;

use super::model::*;
use super::parse::{human, signal_name};
use super::rootcmds;
use super::session::restores;

const DAY: i64 = 86_400;
pub const MB: u64 = 1_000_000;

fn when(t: i64) -> String {
    chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn ev(command: &str, count: Option<u64>, note: impl Into<String>) -> Evidence {
    Evidence { command: command.into(), count, note: note.into() }
}

pub fn safe_id(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

/// Crashes that came in bursts of 3 or more within 3 minutes: how many bursts, and what share of
/// the crashes were in one. "Right after login or boot" is the usual reason for such a burst.
pub fn bursts(times: &[i64]) -> (usize, f64) {
    let mut t = times.to_vec();
    t.sort_unstable();
    let (mut groups, mut cur): (Vec<usize>, usize) = (vec![], 0);
    for (i, x) in t.iter().enumerate() {
        if i > 0 && x - t[i - 1] > 180 {
            groups.push(cur);
            cur = 0;
        }
        cur += 1;
    }
    if cur > 0 {
        groups.push(cur);
    }
    let big: Vec<usize> = groups.into_iter().filter(|g| *g >= 3).collect();
    let share = if t.is_empty() { 0.0 } else { big.iter().sum::<usize>() as f64 / t.len() as f64 };
    (big.len(), share)
}

/// The entries that restore a program: the saved-session groups and autostart files.
pub fn restoring<'a>(session: &'a [SessionEntry], exe: &str) -> Vec<&'a SessionEntry> {
    session.iter().filter(|s| restores(&s.command, exe)).collect()
}

fn crash_causes(f: &Facts, env: &Env) -> Vec<Cause> {
    let (Some(all), cmd) = (f.crashes.get(), f.crashes.command.as_str()) else { return vec![] };
    let session: &[SessionEntry] = f.session.get().map(|v| v.as_slice()).unwrap_or(&[]);
    let mut by: BTreeMap<String, Vec<&CoreEntry>> = BTreeMap::new();
    for e in all.iter().filter(|e| e.time > env.now - 30 * DAY) {
        by.entry(e.program()).or_default().push(e);
    }
    let mut out = Vec::new();
    let mut other: Vec<(String, usize, u64)> = Vec::new();
    for (program, rows) in by {
        let (n30, n7) = (rows.len(), rows.iter().filter(|e| e.time > env.now - 7 * DAY).count());
        let bytes: u64 = rows.iter().filter(|e| e.corefile == "present").map(|e| e.size).sum();
        if n30 < 3 {
            other.push((program, n30, bytes));
            continue;
        }
        let mut sigs: BTreeMap<i32, usize> = BTreeMap::new();
        rows.iter().for_each(|e| *sigs.entry(e.sig).or_default() += 1);
        let sig = sigs.iter().max_by_key(|(_, n)| **n).map(|(s, _)| *s).unwrap_or(0);
        let (nb, share) = bursts(&rows.iter().map(|e| e.time).collect::<Vec<_>>());
        let pattern = nb >= 2 && share >= 0.8;
        let exe = rows[0].exe.clone();
        let restorers = restoring(session, &exe);
        let present = rows.iter().filter(|e| e.corefile == "present").count();
        let first = rows.iter().map(|e| e.time).min().unwrap_or(0);
        let last = rows.iter().map(|e| e.time).max().unwrap_or(0);
        let mut summary = format!("{program} crashed {n30} times in 30 days ({n7} in the last 7), signal {sig} {}", signal_name(sig));
        if present > 0 {
            summary.push_str(&format!("; {present} core dumps are kept, about {} each, {} in all", human(bytes / present as u64), human(bytes)));
        }
        summary.push_str(&format!(". First {}, last {}.", when(first), when(last)));
        if pattern {
            summary.push_str(&format!(" It crashes in bursts right after login or boot ({nb} bursts, {:.0}% of the crashes): at every login.", share * 100.0));
        }
        if !restorers.is_empty() {
            summary.push_str(&format!(" {} saved-session or autostart entries restore it (or a helper from its folder) at login.", restorers.len()));
        }
        let mut evidence = vec![ev(cmd, Some(n30 as u64), format!("{n30} crashes of {program} in 30 days, {n7} in 7 days, {present} core dumps present")), ev("burst check on the crash times", Some(nb as u64), format!("{nb} bursts of 3 or more crashes within 3 minutes cover {:.0}% of them", share * 100.0))];
        if !session.is_empty() || f.session.value.is_some() {
            evidence.push(ev(&f.session.command, Some(restorers.len() as u64), "entries that restore it".to_string()));
        }
        let mut actions = Vec::new();
        if !restorers.is_empty() {
            actions.push(Action::NoRoot { what: format!("Remove {} saved-session or autostart entries that restore {program} at login (each edited file is copied next to itself first, and Changes can undo it). It applies at the next login.", restorers.len()), reversible: true });
        }
        let mut cmds = Vec::new();
        if present > 0 {
            cmds.extend(rootcmds::coredump_cmds());
        }
        if !cmds.is_empty() {
            actions.push(Action::OwnerCommand { commands: cmds });
        }
        actions.push(Action::NotFixable { reason: format!("Why {program} aborts is a bug in {exe}: update it or report it; running programs keep crashing until restarted.") });
        out.push(Cause {
            id: format!("crash:{}", safe_id(&program)),
            title: format!("{program}: {n30} crashes (signal {sig} {})", signal_name(sig)),
            area: "crashes".into(),
            count: n30 as u64,
            bytes,
            confidence: if pattern || n30 >= 10 { Confidence::High } else { Confidence::Medium },
            summary,
            evidence,
            items: restorers.iter().map(|r| format!("{} {} -> {}", if r.kind == SessionKind::Autostart { "autostart" } else { "saved session" }, r.file.display(), r.command.chars().take(100).collect::<String>())).collect(),
            actions,
        });
    }
    if !other.is_empty() {
        let n: usize = other.iter().map(|o| o.1).sum();
        let bytes: u64 = other.iter().map(|o| o.2).sum();
        let mut cmds = vec![];
        if bytes > 0 {
            cmds.extend(rootcmds::coredump_cmds());
        }
        let mut actions = vec![];
        if !cmds.is_empty() {
            actions.push(Action::OwnerCommand { commands: cmds });
        }
        actions.push(Action::NotFixable { reason: "One-off crashes without a pattern: nothing to fix, and no program crashed 3 times.".into() });
        out.push(Cause {
            id: "crash:other".into(),
            title: format!("{n} one-off crashes"),
            area: "crashes".into(),
            count: n as u64,
            bytes,
            confidence: Confidence::Low,
            summary: format!("{} programs crashed once or twice in 30 days: {}.", other.len(), other.iter().take(6).map(|o| o.0.as_str()).collect::<Vec<_>>().join(", ")),
            evidence: vec![ev(cmd, Some(n as u64), "crashes of programs with fewer than 3")],
            items: other.iter().take(10).map(|o| format!("{} x{}", o.0, o.1)).collect(),
            actions,
        });
    }
    out
}

fn unit_causes(f: &Facts) -> Vec<Cause> {
    let mut out = Vec::new();
    for (user, p) in [(false, &f.failed_system), (true, &f.failed_user)] {
        let Some(units) = p.get().filter(|u| !u.is_empty()) else { continue };
        let scope = if user { "user" } else { "system" };
        let actions = if user {
            vec![Action::NoRoot { what: format!("Reset the failed state of {} user units (it clears a display flag; the unit names are recorded and it cannot be undone). Look at why they failed first.", units.len()), reversible: false }]
        } else {
            vec![Action::OwnerCommand { commands: rootcmds::failed_system_cmd() }]
        };
        out.push(Cause {
            id: format!("units:{scope}"),
            title: format!("{} failed {scope} units", units.len()),
            area: "units".into(),
            count: units.len() as u64,
            bytes: 0,
            confidence: Confidence::High,
            summary: format!("{} {scope} units are in the failed state: {}.", units.len(), units.iter().take(3).map(|u| u.name.as_str()).collect::<Vec<_>>().join(", ")),
            evidence: vec![ev(&p.command, Some(units.len() as u64), "failed units".to_string())],
            items: units.iter().map(|u| format!("{} {}{}", u.name, u.description, if u.since.is_empty() { String::new() } else { format!(" (since {})", u.since) })).collect(),
            actions,
        });
    }
    out
}

/// The dump files KAgent may move to the trash without root: the owner's own, older than the age limit
/// (or named). `/var/crash` files are owned by the user who crashed.
pub fn removable_dumps<'a>(rows: &'a [DumpFile], uid: u32, now: i64, named: &[std::path::PathBuf]) -> Vec<&'a DumpFile> {
    rows.iter().filter(|r| r.uid == uid && super::guard::dump_deletable(&r.path, r.mtime, now, named)).collect()
}

/// The RAM-backed entries KAgent may remove: a known pattern, the owner's, a real folder, held by nobody.
pub fn removable_ram(entries: &[RamEntry], uid: u32, only_kagent: Option<bool>) -> Vec<&RamEntry> {
    entries
        .iter()
        .filter(|e| e.pattern.is_some() && e.uid == uid && e.is_dir && !e.is_symlink && e.held_by.is_empty())
        .filter(|e| only_kagent.is_none_or(|k| (e.pattern.as_deref() == Some("kagent")) == k))
        .collect()
}

fn ram_causes(f: &Facts, env: &Env) -> Vec<Cause> {
    let Some(entries) = f.ram.get() else { return vec![] };
    let mut out = Vec::new();
    for own in [false, true] {
        let rows: Vec<&RamEntry> = entries.iter().filter(|e| e.pattern.is_some() && (e.pattern.as_deref() == Some("kagent")) == own).collect();
        if rows.is_empty() {
            continue;
        }
        let free = removable_ram(entries, env.uid, Some(own));
        let bytes: u64 = rows.iter().map(|e| e.bytes).sum();
        let held = rows.iter().filter(|e| !e.held_by.is_empty()).count();
        let other: u64 = entries.iter().filter(|e| e.pattern.is_none()).map(|e| e.bytes).sum();
        let mut actions = vec![];
        if !free.is_empty() {
            actions.push(Action::NoRoot { what: format!("Remove {} leftover folders ({}) that no process holds. They are in RAM-backed storage, so they are deleted, not moved to the trash, and cannot be put back.", free.len(), human(free.iter().map(|e| e.bytes).sum())), reversible: false });
        }
        if free.len() < rows.len() {
            actions.push(Action::NotFixable { reason: format!("{} entries stay: a process still holds them, or they belong to another user or are not folders.", rows.len() - free.len()) });
        }
        out.push(Cause {
            id: if own { "kagent:temp" } else { "ram:leftovers" }.into(),
            title: if own { "KAgent's own temp folders and test profiles".into() } else { format!("{} leftover folders in RAM-backed storage", rows.len()) },
            area: if own { "kagent" } else { "memory" }.into(),
            count: rows.len() as u64,
            bytes,
            confidence: if free.is_empty() { Confidence::Medium } else { Confidence::High },
            summary: format!("{} folders with names of known leftovers hold {} of RAM-backed space; {held} are held by a running process. Other entries use {} and are never touched.", rows.len(), human(bytes), human(other)),
            evidence: vec![ev(&f.ram.command, Some(rows.len() as u64), format!("{} match a known pattern, {} are free to remove", rows.len(), free.len()))],
            items: rows.iter().take(12).map(|e| format!("{} {}{}", e.path.display(), human(e.bytes), if e.held_by.is_empty() { String::new() } else { format!(" held by pid {}", e.held_by.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",")) })).collect(),
            actions,
        });
    }
    out
}

fn mem_cause(f: &Facts) -> Vec<Cause> {
    let (Some(m), Some(procs)) = (f.mem.get(), f.procs.get()) else { return vec![] };
    let swap_used = m.swap_total_kb.saturating_sub(m.swap_free_kb);
    let low = m.total_kb > 0 && m.available_kb * 5 < m.total_kb;
    let swapping = m.swap_total_kb > 0 && swap_used * 4 > m.swap_total_kb;
    // Swap that is full while memory is free is its own cause (`swap:idle`), not memory pressure.
    if !(low || (swapping && !ram_is_free(m))) {
        return vec![];
    }
    vec![Cause {
        id: "mem:pressure".into(),
        title: "Memory is tight".into(),
        area: "memory".into(),
        count: procs.len() as u64,
        bytes: swap_used * 1024,
        confidence: Confidence::Medium,
        summary: format!("{} of {} RAM available, {} swap in use. The biggest: {}.", human(m.available_kb * 1024), human(m.total_kb * 1024), human(swap_used * 1024), procs.iter().take(3).map(|p| format!("{} {}", p.name, human(p.rss_kb * 1024))).collect::<Vec<_>>().join(", ")),
        evidence: vec![ev(&f.mem.command, None, format!("RAM-backed storage holds {}", human(m.ram_backed_kb * 1024))), ev(&f.procs.command, Some(procs.len() as u64), "largest processes".to_string())],
        items: procs.iter().map(|p| format!("{} (pid {}) {}", p.name, p.pid, human(p.rss_kb * 1024))).collect(),
        actions: vec![Action::NotFixable { reason: "Closing a program is your call; KAgent does not stop programs from here.".into() }],
    }]
}

/// At least half of the RAM can still be had without swapping.
fn ram_is_free(m: &MemInfo) -> bool {
    m.total_kb > 0 && m.available_kb * 2 >= m.total_kb
}

/// Swap holds at least 1 GiB and a quarter of the swap space while at least half of RAM is available:
/// idle pages that were pushed out and stay there (swappiness only moves pages when memory is short).
fn swap_idle_cause(f: &Facts) -> Vec<Cause> {
    let (Some(m), Some(s)) = (f.mem.get(), f.swap.get()) else { return vec![] };
    let used = m.swap_total_kb.saturating_sub(m.swap_free_kb);
    if !(m.swap_total_kb > 0 && used >= 1024 * 1024 && used * 4 > m.swap_total_kb && ram_is_free(m)) {
        return vec![];
    }
    let top: Vec<String> = s.groups.iter().take(3).map(|g| format!("{} {}", g.name, human(g.swap_kb * 1024))).collect();
    let mut summary = format!("{} of {} swap is in use while {} of {} RAM is available. Pages that were idle once stay in swap until a program touches them again; that costs nothing now, only a short delay when a program wakes up.", human(used * 1024), human(m.swap_total_kb * 1024), human(m.available_kb * 1024), human(m.total_kb * 1024));
    if !top.is_empty() {
        summary.push_str(&format!(" The most swap: {}.", top.join(", ")));
    }
    if s.unreadable > 0 {
        summary.push_str(&format!(" Not readable: {} processes.", s.unreadable));
    }
    vec![Cause {
        id: "swap:idle".into(),
        title: "Idle pages in swap while memory is free".into(),
        area: "memory".into(),
        count: s.groups.len().max(1) as u64,
        bytes: used * 1024,
        confidence: if s.sum_differs() { Confidence::Low } else { Confidence::Medium },
        summary,
        evidence: vec![ev(&f.mem.command, None, "swap and RAM".to_string()), ev(&f.swap.command, Some(s.read as u64), format!("{} programs hold swap; the sum over processes is {}", s.groups.len(), human(s.sum_kb * 1024)))],
        items: s.groups.iter().take(8).map(|g| format!("{} ({} processes, biggest pid {}) swap {}, in RAM {}", g.name, g.procs, g.top_pid, human(g.swap_kb * 1024), human(g.rss_kb * 1024))).collect(),
        actions: vec![Action::NotFixable { reason: "Nothing here needs fixing. Emptying swap needs root (swapoff) and the pages come back when used; KAgent changes neither swap nor swappiness from here.".into() }],
    }]
}

fn kagent_journal_cause(f: &Facts) -> Vec<Cause> {
    let Some(j) = f.own_journals.get().filter(|j| j.count > 0) else { return vec![] };
    vec![Cause {
        id: "kagent:journals".into(),
        title: format!("{} old change journals", j.count),
        area: "kagent".into(),
        count: j.count,
        bytes: j.bytes,
        confidence: Confidence::High,
        summary: format!("{} entries of KAgent's change journal are older than 180 days ({}).", j.count, human(j.bytes)),
        evidence: vec![ev(&f.own_journals.command, Some(j.count), "entries older than 180 days".to_string())],
        items: vec![],
        actions: vec![Action::NotFixable { reason: "They hold the undo of past changes: delete them by hand only if you accept losing that undo.".into() }],
    }]
}

pub fn group_causes(f: &Facts, env: &Env) -> Vec<Cause> {
    let mut v = crash_causes(f, env);
    v.extend(unit_causes(f));
    v.extend(super::group_disk::disk_causes(f, env));
    v.extend(ram_causes(f, env));
    v.extend(mem_cause(f));
    v.extend(swap_idle_cause(f));
    v.extend(kagent_journal_cause(f));
    v.retain(|c| c.count > 0 || c.bytes > 0);
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(b.count.cmp(&a.count)).then(a.id.cmp(&b.id)));
    v
}

/// Reports for the areas that could not be read.
pub fn unavailable(f: &Facts) -> Vec<Unavailable> {
    let mut out = Vec::new();
    let mut add = |area: &str, command: &str, reason: &Option<String>| {
        if let Some(r) = reason.as_ref().filter(|r| !r.is_empty()) {
            out.push(Unavailable { area: area.into(), command: command.into(), reason: r.clone() });
        }
    };
    add("crashes", &f.crashes.command, &f.crashes.unavailable);
    add("crash reports", &f.crash_reports.command, &f.crash_reports.unavailable);
    add("failed system units", &f.failed_system.command, &f.failed_system.unavailable);
    add("failed user units", &f.failed_user.command, &f.failed_user.unavailable);
    add("journals", &f.journal_bytes.command, &f.journal_bytes.unavailable);
    add("package cache", &f.pkg_cache.command, &f.pkg_cache.unavailable);
    add("containers", &f.containers.command, &f.containers.unavailable);
    add("flatpak", &f.flatpak.command, &f.flatpak.unavailable);
    add("snap", &f.snap.command, &f.snap.unavailable);
    add("old kernels", &f.kernels.command, &f.kernels.unavailable);
    add("memory", &f.mem.command, &f.mem.unavailable);
    add("change journal", &f.own_journals.command, &f.own_journals.unavailable);
    out
}
