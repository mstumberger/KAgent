//! A line typed at the terminal: a passphrase without echo, or an answer. From `/dev/tty`, never from standard input, so that a pipe can not
//! answer. The echo comes back when the prompt ends, whatever ends it. `std` has none of it; this is the one place that calls `termios`.

use std::fs::File;
use std::io::{Error, ErrorKind, Read, Write};
use std::os::unix::io::AsRawFd;

/// The longest line that is read.
const LONGEST: usize = 1024;

/// The terminal this program was started at.
pub fn terminal() -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty")
}

/// The terminal's settings of before, set again when it goes.
struct Quiet<'a> {
    tty: &'a File,
    before: libc::termios,
}

impl<'a> Quiet<'a> {
    fn new(tty: &'a File) -> std::io::Result<Self> {
        // SAFETY: `termios` is plain data for which all zeroes is a valid value; `tcgetattr` only writes to it, during the call.
        let mut before: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: the descriptor is open for as long as `tty` is borrowed, and the pointer is to a live local.
        if unsafe { libc::tcgetattr(tty.as_raw_fd(), &mut before) } != 0 {
            return Err(Error::last_os_error());
        }
        let mut quiet = before;
        quiet.c_lflag &= !libc::ECHO;
        quiet.c_lflag |= libc::ECHONL;
        // SAFETY: as above; `tcsetattr` only reads the settings. What was typed before the prompt is thrown away with TCSAFLUSH.
        if unsafe { libc::tcsetattr(tty.as_raw_fd(), libc::TCSAFLUSH, &quiet) } != 0 {
            return Err(Error::last_os_error());
        }
        Ok(Self { tty, before })
    }
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        // SAFETY: as in `new`.
        unsafe { libc::tcsetattr(self.tty.as_raw_fd(), libc::TCSAFLUSH, &self.before) };
    }
}

/// Ask `prompt` at `tty` and read one line, without echo when `hidden`. `stopped` is asked five times a second.
pub fn ask(tty: &File, prompt: &str, hidden: bool, stopped: &dyn Fn() -> bool) -> std::io::Result<String> {
    let _quiet = if hidden { Some(Quiet::new(tty)?) } else { None };
    let mut to = tty;
    to.write_all(prompt.as_bytes())?;
    to.flush()?;
    let mut line: Vec<u8> = Vec::with_capacity(LONGEST);
    while !line.contains(&b'\n') {
        if stopped() {
            return Err(Error::other("stopped"));
        }
        let mut one = libc::pollfd { fd: tty.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid `pollfd` that lives through the call, and its count is 1.
        if unsafe { libc::poll(&mut one, 1, 200) } <= 0 {
            continue;
        }
        let mut buf = [0u8; 256];
        let mut from = tty;
        let n = match from.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            return Err(Error::new(ErrorKind::UnexpectedEof, "nothing was typed"));
        }
        line.extend_from_slice(&buf[..n]);
        if line.len() > LONGEST {
            return Err(Error::other("the line is too long"));
        }
    }
    line.truncate(line.iter().position(|b| *b == b'\n').unwrap_or(line.len()));
    String::from_utf8(line).map_err(|_| Error::other("it is not valid text"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::io::FromRawFd;

    /// A pseudo terminal: the side a person types at, and the side the program has.
    fn pair() -> (File, File) {
        let (mut person, mut program) = (0, 0);
        // SAFETY: two live integers are written; name, settings and size may be null.
        let r = unsafe { libc::openpty(&mut person, &mut program, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        assert_eq!(r, 0);
        // SAFETY: both descriptors were just opened and belong to nobody else.
        unsafe { (File::from_raw_fd(person), File::from_raw_fd(program)) }
    }

    fn echoes(tty: &File) -> bool {
        // SAFETY: as in `Quiet::new`.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: as in `Quiet::new`.
        assert_eq!(unsafe { libc::tcgetattr(tty.as_raw_fd(), &mut t) }, 0);
        t.c_lflag & libc::ECHO != 0
    }

    #[test]
    fn a_hidden_line_is_not_shown_and_the_echo_comes_back() {
        let (mut person, program) = pair();
        assert!(echoes(&program));
        let typed = std::thread::scope(|s| {
            let asked = s.spawn(|| ask(&program, "Passphrase: ", true, &|| false));
            while echoes(&program) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            person.write_all("made up žš\n".as_bytes()).unwrap();
            asked.join().unwrap().unwrap()
        });
        assert_eq!(typed, "made up žš");
        assert!(echoes(&program));
        let mut shown = [0u8; 200];
        let n = person.read(&mut shown).unwrap();
        let shown = String::from_utf8_lossy(&shown[..n]).into_owned();
        assert!(shown.contains("Passphrase:") && !shown.contains("made"), "{shown}");
    }

    #[test]
    fn a_stop_ends_the_prompt_and_the_echo_comes_back() {
        let (_person, program) = pair();
        let stopped = std::sync::atomic::AtomicBool::new(true);
        assert!(ask(&program, "", true, &|| stopped.load(std::sync::atomic::Ordering::Relaxed)).is_err());
        assert!(echoes(&program));
    }
}
