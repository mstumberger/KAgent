//! `kagentd backup` (docs/specs/backup.md): one checked file with everything KAgent stores that cannot be made or fetched again. It reads the
//! files itself and never calls the daemon.

mod check;
mod collect;
mod folder;
mod keys;
mod locked;
mod make;
mod manifest;
mod outside;
mod report;
mod restore;
mod snapshot;
mod source;
mod stores;
mod tidy;
mod write;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::Utc;

use crate::paths::Paths;
use keys::{Desktop, Terminal};
use locked::Lock;
use make::make;
use snapshot::Stop;
use source::Source;

/// The exit codes (backup.md section 1).
const GOOD: i32 = 0;
const FAILED: i32 = 1;
const WRONG_USE: i32 = 2;
const NOT_ALL: i32 = 3;

const USAGE: &str = "usage: kagentd backup [--to DIR] [--dry-run]     make a backup, check it, remove old ones\n       kagentd backup --with-keys [--to DIR]  the same with your keys, encrypted with a passphrase\n       kagentd backup list [--to DIR]         the backups of a folder\n       kagentd backup verify FILE             read a backup and compare it with its list\n       kagentd backup restore FILE --into DIR unpack a backup into a new or empty folder";

#[derive(Debug, PartialEq)]
enum Asked {
    Make { to: Option<PathBuf>, dry_run: bool, keys: bool },
    List { to: Option<PathBuf> },
    Verify(PathBuf),
    Restore { file: PathBuf, into: PathBuf },
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let (mut to, mut into, mut dry_run, mut keys, mut words) = (None, None, false, false, Vec::new());
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(rest.next().filter(|d| !d.is_empty()).ok_or("--to needs a folder")?)),
            "--into" => into = Some(PathBuf::from(rest.next().filter(|d| !d.is_empty()).ok_or("--into needs a folder")?)),
            "--dry-run" => dry_run = true,
            "--with-keys" => keys = true,
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            a => words.push(a),
        }
    }
    if keys && !words.is_empty() {
        return Err("--with-keys belongs to making a backup".into());
    }
    if let (["restore", file], false, None, Some(into)) = (words.as_slice(), dry_run, &to, &into) {
        return Ok(Asked::Restore { file: file.into(), into: into.clone() });
    }
    if words.first() == Some(&"restore") {
        return Err("restore needs a file and --into with a new or empty folder".into());
    }
    if into.is_some() {
        return Err("--into belongs to restore".into());
    }
    match (words.as_slice(), dry_run, &to) {
        ([], ..) => Ok(Asked::Make { to, dry_run, keys }),
        (["list"], false, _) => Ok(Asked::List { to }),
        (["verify", file], false, None) => Ok(Asked::Verify(file.into())),
        _ => Err("this is not a command of backup".into()),
    }
}

/// `kagentd backup ...`; the exit code.
pub fn main(args: &[String]) -> i32 {
    let asked = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return WRONG_USE;
        }
    };
    let stopped = stop_on_signals();
    let stop = Stop(stopped);
    let paths = Paths::resolve();
    match asked {
        Asked::Make { to, dry_run: true, keys } => dry_run(&paths, to, keys),
        Asked::Make { to, keys, .. } => {
            let dir = to.unwrap_or_else(|| folder::default_dir(&paths));
            let made = if keys {
                Terminal::open(&stop).and_then(|mut t| keys::new_lock(&mut t)).and_then(|lock| make(&paths, dir, Utc::now(), Some(&lock), &mut Desktop, &stop))
            } else {
                make(&paths, dir, Utc::now(), None, &mut Desktop, &stop)
            };
            told(made, "no backup was made", |m| {
                print!("{}", report::made(&m));
                if m.manifest.lists.unreadable.is_empty() { GOOD } else { NOT_ALL }
            })
        }
        Asked::List { to } => list(&to.unwrap_or_else(|| folder::default_dir(&paths))),
        Asked::Restore { file, into } => {
            let done = lock_of(&file, &stop).and_then(|lock| restore::restore(&paths, &file, &into, lock.as_ref(), &stop));
            told(done, "nothing was restored", |done| {
                print!("{}", report::restored(&done, &paths));
                if done.keys.is_empty() {
                    return GOOD;
                }
                println!();
                told(Terminal::open(&stop), "the keys of the desktop keyring were not put back", |mut t| {
                    print!("{}", report::returned(&keys::offer(&done.keys, &mut Desktop, &mut t)));
                    GOOD
                })
            })
        }
        Asked::Verify(file) => {
            let read = lock_of(&file, &stop).and_then(|lock| Source::new(&file, lock.as_ref()).and_then(|mut s| check::verify(&mut s, &stop).map_err(|why| why.join("\n  "))));
            told(read, &format!("not good: {}", file.display()), |m| {
                println!("good: {} files, made {} by KAgent {} ({})", m.files.len(), report::at(m.head.created_at), m.head.version, m.head.commit);
                GOOD
            })
        }
    }
}

/// Go on with what worked, or say why it did not.
fn told<T>(done: Result<T, String>, what: &str, go_on: impl FnOnce(T) -> i32) -> i32 {
    match done {
        Ok(t) => go_on(t),
        Err(e) => {
            eprintln!("{what}: {}", e.lines().map(report::plain).collect::<Vec<_>>().join("\n"));
            FAILED
        }
    }
}

/// The passphrase of a file that has one, asked at the terminal.
fn lock_of(file: &Path, stop: &Stop) -> Result<Option<Lock>, String> {
    if !tidy::has_keys(file) {
        return Ok(None);
    }
    Terminal::open(stop).and_then(|mut t| keys::known_lock(&mut t)).map(Some)
}

/// Ctrl+C or a TERM ends the work at the next step, which then cleans up; a second one ends the program.
fn stop_on_signals() -> &'static AtomicBool {
    static STOPPED: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        use tokio::signal::unix::{signal, SignalKind};
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async {
            let (Ok(mut int), Ok(mut term)) = (signal(SignalKind::interrupt()), signal(SignalKind::terminate())) else { return };
            loop {
                tokio::select! { _ = int.recv() => {}, _ = term.recv() => {} }
                if STOPPED.swap(true, Ordering::Relaxed) {
                    std::process::exit(FAILED);
                }
            }
        });
    });
    &STOPPED
}

fn dry_run(paths: &Paths, to: Option<PathBuf>, keys: bool) -> i32 {
    let dir = to.unwrap_or_else(|| folder::default_dir(paths));
    if let Err(e) = folder::allowed(&dir, paths) {
        eprintln!("{e}");
        return FAILED;
    }
    print!("{}", report::would(&collect::collect(paths, keys), &dir));
    GOOD
}

fn list(dir: &Path) -> i32 {
    match tidy::backups(dir) {
        Ok(all) if all.is_empty() => println!("no backups in {}", dir.display()),
        Ok(all) => {
            for (t, p) in all {
                let size = report::size(std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0));
                if tidy::has_keys(&p) {
                    println!("{}  {size:>9}  with keys, encrypted  {}", report::at(t), p.display());
                    continue;
                }
                match Source::new(&p, None).and_then(|mut s| check::head(&mut s)) {
                    Ok(h) => println!("{}  {size:>9}  KAgent {} ({})  {}", report::at(h.created_at), h.version, h.commit, p.display()),
                    Err(e) => println!("not usable  {size:>9}  {}: {e}", p.display()),
                }
            }
            println!("The time and the version are read from each file, of an encrypted one the time is that of its name. To check a whole one: kagentd backup verify FILE");
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("no backups in {}", dir.display()),
        Err(e) => {
            eprintln!("{}: {e}", dir.display());
            return FAILED;
        }
    }
    GOOD
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_keys;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_odd;
#[cfg(test)]
mod tests_restore;
#[cfg(test)]
mod tests_worklog;
