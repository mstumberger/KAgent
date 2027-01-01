//! The encryption of a backup with keys (backup.md section 5.1): the system's `gpg --symmetric`, fed through pipes. Nothing of it is on the disk
//! in plain, and the passphrase is in no argument, no variable and no file: it is the first line of the program's input.

use std::fs::File;
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

use kagent_core::platform::trusted::{find, Found};

/// The shortest passphrase, in characters.
pub const SHORTEST: usize = 12;

/// Overwritten when it goes. No `Debug`, no `Display`.
pub struct Passphrase(String);

impl Passphrase {
    pub fn new(typed: String) -> Self {
        Self(typed)
    }

    pub fn long_enough(&self) -> bool {
        self.0.chars().count() >= SHORTEST
    }

    pub fn same(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    /// The first line `gpg` reads.
    fn send(&self, to: &mut impl Write) -> std::io::Result<()> {
        to.write_all(self.0.as_bytes())?;
        to.write_all(b"\n")
    }
}

impl Drop for Passphrase {
    fn drop(&mut self) {
        let mut b = std::mem::take(&mut self.0).into_bytes();
        b.fill(0);
        std::hint::black_box(&b);
    }
}

/// `gpg` with a passphrase, and an empty folder of its own: the owner's `gpg.conf`, keys and agent play no part.
pub struct Lock {
    program: PathBuf,
    pass: Passphrase,
    home: Home,
}

/// A private folder in the temporary one, gone with the lock. It gets nothing but gpg's own empty key list.
struct Home(PathBuf);

impl Home {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("kagent-gpg-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        // A name that is taken, also by a link, is an error.
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map(|()| Self(dir))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn gpg() -> Result<PathBuf, String> {
    match find("gpg") {
        Found::Trusted(p) => Ok(p),
        Found::Missing => Err("a backup with keys needs the program gpg (package gnupg), and it is not installed".into()),
        Found::Untrusted(why) => Err(format!("gpg is not the system's own: {why}")),
    }
}

impl Lock {
    pub fn new(program: PathBuf, pass: Passphrase) -> Result<Self, String> {
        Ok(Self { program, pass, home: Home::new().map_err(|e| format!("a temporary folder: {e}"))? })
    }

    fn command(&self) -> Command {
        let mut c = kagent_core::footprint::std_command(&self.program);
        c.arg("--homedir").arg(&self.home.0);
        c.args(["--no-options", "--batch", "--quiet", "--no-autostart", "--no-symkey-cache", "--pinentry-mode", "loopback", "--passphrase-fd", "0"]);
        c.env("LC_ALL", "C").stdin(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    /// What is written goes into `out` encrypted.
    pub fn seal(&self, out: File) -> std::io::Result<Sealing> {
        let mut c = self.command();
        c.args(["--symmetric", "--cipher-algo", "AES256", "--s2k-digest-algo", "SHA512", "--s2k-mode", "3", "--s2k-count", "65011712", "--compress-algo", "none"]);
        let mut child = c.stdout(out).spawn()?;
        let mut to = child.stdin.take().ok_or_else(|| Error::other("gpg has no input"))?;
        self.pass.send(&mut to)?;
        Ok(Sealing { child, to: Some(to) })
    }

    /// The plain content of `file`, from its start. The end of it is an error unless `gpg` said that all of it was right.
    pub fn open(&self, file: &File) -> std::io::Result<Opened> {
        let mut from = file.try_clone()?;
        from.seek(SeekFrom::Start(0))?;
        let mut child = self.command().arg("--decrypt").stdout(Stdio::piped()).spawn()?;
        let mut to = child.stdin.take().ok_or_else(|| Error::other("gpg has no input"))?;
        let out = child.stdout.take();
        self.pass.send(&mut to)?;
        // gpg stops reading at a wrong passphrase: a broken pipe here is told by its exit code.
        let feeder = std::thread::spawn(move || drop(std::io::copy(&mut from, &mut to)));
        Ok(Opened { child, out, feeder: Some(feeder) })
    }
}

/// The first line `gpg` complained with.
fn complaint(child: &mut Child) -> String {
    let mut said = String::new();
    if let Some(e) = child.stderr.take() {
        let _ = e.take(4096).read_to_string(&mut said);
    }
    said.lines().next().unwrap_or("no reason given").to_string()
}

pub struct Sealing {
    child: Child,
    to: Option<ChildStdin>,
}

impl Sealing {
    pub fn finish(mut self) -> std::io::Result<()> {
        drop(self.to.take());
        let said = complaint(&mut self.child);
        if self.child.wait()?.success() { Ok(()) } else { Err(Error::other(format!("gpg did not encrypt it: {said}"))) }
    }
}

impl Write for Sealing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.to.as_mut().ok_or_else(|| Error::other("closed"))?.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.to.as_mut().map_or(Ok(()), |t| t.flush())
    }
}

impl Drop for Sealing {
    fn drop(&mut self) {
        // After `finish` it has ended and this does nothing.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Opened {
    child: Child,
    out: Option<ChildStdout>,
    feeder: Option<JoinHandle<()>>,
}

impl Read for Opened {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(out) = self.out.as_mut() else { return Ok(0) };
        let n = out.read(buf)?;
        if n > 0 || buf.is_empty() {
            return Ok(n);
        }
        self.out = None;
        let said = complaint(&mut self.child);
        // gpg gives out what it could read of a changed file and says only at the end that it was changed.
        if self.child.wait()?.success() { Ok(0) } else { Err(Error::new(ErrorKind::InvalidData, format!("the passphrase is wrong, or the file is damaged ({said})"))) }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.out = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(f) = self.feeder.take() {
            let _ = f.join();
        }
    }
}

/// Whether the file begins as `gpg --symmetric` begins one: a packet with a key made of a passphrase.
pub fn looks_locked(path: &Path) -> bool {
    let mut first = [0u8; 1];
    super::collect::open(path).and_then(|mut f| f.read_exact(&mut first)).is_ok() && matches!(first[0], 0x8c | 0xc3)
}
