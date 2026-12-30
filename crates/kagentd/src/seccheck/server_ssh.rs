//! The one place that starts ssh (security-checks.md section 18.1 V1, V2, V4 and V7; security work). The command line is fixed but for
//! the registered alias, the environment is cleared, stdin is a token line and a constant script, and what ssh says on stderr is only
//! looked at to pick one of a few fixed sentences.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use super::host;
use super::server_script::{PROOF_SCRIPT, SCRIPT};

/// Of one check and of one proof read.
pub const SSH_TIME: Duration = Duration::from_secs(60);
pub const ANSWER_MAX: usize = 1024 * 1024;
/// The most of the proof file that is taken.
pub const PROOF_MAX: usize = 200;
const PATH: &str = "/usr/local/bin:/usr/bin:/bin";

pub const NOT_INSTALLED: &str = "ssh is not installed";
pub const UNKNOWN_HOST: &str = "the host key is not known: connect once yourself with ssh";
pub const CHANGED_HOST: &str = "the host key is not the one ssh knows: check the server yourself before anything else";
pub const TOOK_TOO_LONG: &str = "took too long";
pub const TOO_BIG: &str = "the server answered with more than 1 MiB";
pub const OLD_SSH: &str = "this ssh is older than 8.7";

const OPTIONS: [&str; 24] = [
    "BatchMode=yes", "StrictHostKeyChecking=yes", "ForwardAgent=no", "ForwardX11=no", "ClearAllForwardings=yes", "PermitLocalCommand=no",
    "ControlMaster=no", "ControlPath=none", "RequestTTY=no", "RemoteCommand=none", "ConnectTimeout=10", "ServerAliveInterval=15",
    "ServerAliveCountMax=2", "PasswordAuthentication=no", "KbdInteractiveAuthentication=no", "NumberOfPasswordPrompts=0", "UpdateHostKeys=no",
    // What the owner's config could otherwise switch on. The first three need OpenSSH 8.7.
    "ForkAfterAuthentication=no", "SessionType=default", "StdinNull=no", "Tunnel=no", "GSSAPIDelegateCredentials=no", "AddKeysToAgent=no",
    "VerifyHostKeyDNS=no",
];
const LOG_LEVEL: &str = "LogLevel=ERROR";

/// Where ssh is and what it may see. A test gives a fake program and a temporary home.
#[derive(Debug, Clone)]
pub struct Ssh {
    /// Tried in order; never `PATH`.
    pub programs: Vec<PathBuf>,
    /// The three names of the daemon's environment the child gets, and no other: the rest of it is never held.
    kept: Vec<(&'static str, OsString)>,
    pub time: Duration,
}

/// What a connection gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The exit status of the remote shell.
    pub status: i32,
    pub out: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    NotInstalled,
    /// The answer passed the cap that was asked for.
    TooBig,
    Failed(&'static str),
}

impl Gone {
    pub fn why(self) -> &'static str {
        match self {
            Self::NotInstalled => NOT_INSTALLED,
            Self::TooBig => TOO_BIG,
            Self::Failed(why) => why,
        }
    }
}

/// The whole command line after the program (V1). An alias that is not one is refused here again.
pub fn arguments(alias: &str) -> Result<Vec<String>, Gone> {
    let alias = host::alias(alias).map_err(|_| Gone::Failed("this is not an ssh alias"))?;
    let mut out = vec!["-T".to_string()];
    for option in OPTIONS.iter().chain([&LOG_LEVEL]) {
        out.extend(["-o".to_string(), (*option).to_string()]);
    }
    out.extend(["--".to_string(), alias, "sh".to_string()]);
    Ok(out)
}

fn token_ok(token: &str) -> Result<(), Gone> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Gone::Failed("the run has no token"));
    }
    Ok(())
}

/// What the check connection sends: the token line, then the constant script. The token is the daemon's own 32 hex characters.
pub fn check_input(token: &str) -> Result<Vec<u8>, Gone> {
    token_ok(token)?;
    Ok(["T=", token, "\n", SCRIPT].concat().into_bytes())
}

/// The two numbers a pass of the attack signs sends (section 19.2).
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub enum Number {
    /// `S`: the moment the login lines are read from, in seconds since 1970.
    Since,
    /// `O`: the first byte of the web log that is read, the file's first being 1.
    From,
}

/// The one way such a line is made: a fixed name and decimal digits. No text reaches it.
#[cfg(test)]
pub fn assignment(name: Number, value: u64) -> String {
    let name = match name {
        Number::Since => "S",
        Number::From => "O",
    };
    format!("{name}={value}\n")
}

/// What a pass of the attack signs sends: the token, the two numbers, then the constant script.
#[cfg(test)]
pub fn signs_input(token: &str, since: u64, from: u64) -> Result<Vec<u8>, Gone> {
    token_ok(token)?;
    Ok(["T=", token, "\n", &assignment(Number::Since, since), &assignment(Number::From, from), super::server_script::SIGNS_SCRIPT].concat().into_bytes())
}

pub fn proof_input() -> Vec<u8> {
    PROOF_SCRIPT.as_bytes().to_vec()
}

/// Kills ssh and what it started (a ProxyCommand) unless it has been reaped.
struct Group(Option<i32>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            // SAFETY: a signal to the group this very child was started as the leader of; it is not reaped yet.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
    }
}

/// At most `max` bytes; `false`: there was more.
async fn read_capped(from: &mut (impl AsyncRead + Unpin), max: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    (&mut *from).take(max as u64 + 1).read_to_end(&mut out).await?;
    let whole = out.len() <= max;
    out.truncate(max);
    Ok((out, whole))
}

/// The sentence for ssh's own failure (exit 255). Nothing of what it wrote is passed on.
fn said_by_ssh(error: &[u8]) -> &'static str {
    let text = String::from_utf8_lossy(error);
    // Only about the command line of this file: a bad line of the owner's config is named with its path.
    if text.lines().any(|l| l.starts_with("command-line") && l.contains("Bad configuration option")) {
        OLD_SSH
    } else if text.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        CHANGED_HOST
    } else if text.contains("Host key verification failed") {
        UNKNOWN_HOST
    } else if text.contains("Permission denied") {
        "the server refused the login: ssh could not use a key"
    } else if text.contains("Could not resolve hostname") {
        "the server's name could not be resolved"
    } else {
        "ssh could not connect to the server"
    }
}

impl Ssh {
    pub fn system() -> Self {
        Self::new(["/usr/bin/ssh", "/bin/ssh", "/usr/local/bin/ssh"].map(PathBuf::from).to_vec(), std::env::vars_os(), SSH_TIME)
    }

    /// Of `daemon_env` only `HOME`, `USER` and `SSH_AUTH_SOCK` are taken.
    pub fn new(programs: Vec<PathBuf>, daemon_env: impl IntoIterator<Item = (OsString, OsString)>, time: Duration) -> Self {
        let kept = daemon_env.into_iter().filter_map(|(k, v)| ["HOME", "USER", "SSH_AUTH_SOCK"].into_iter().find(|name| k == *name).map(|name| (name, v))).collect();
        Self { programs, kept, time }
    }

    /// For what must start no ssh at all (the self test).
    pub fn none() -> Self {
        Self::new(Vec::new(), [], SSH_TIME)
    }

    pub fn program(&self) -> Option<&PathBuf> {
        self.programs.iter().find(|p| p.is_file())
    }

    /// All the child gets (V2).
    pub fn environment(&self) -> Vec<(&'static str, OsString)> {
        let mut out = vec![("PATH", OsString::from(PATH)), ("LANG", OsString::from("C"))];
        out.extend(self.kept.iter().cloned());
        out
    }

    /// One connection. It ends with the answer, with its time or when the caller is dropped (Stop): then ssh is killed.
    pub async fn run(&self, alias: &str, input: Vec<u8>, max: usize) -> Result<Answer, Gone> {
        let arguments = arguments(alias)?;
        let program = self.program().ok_or(Gone::NotInstalled)?;
        kagent_core::footprint::note_spawn("ssh");
        let mut command = tokio::process::Command::new(program);
        command.args(&arguments).env_clear().envs(self.environment()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).kill_on_drop(true);
        let mut child = command.spawn().map_err(|_| Gone::Failed("ssh could not be started"))?;
        let mut group = Group(child.id().and_then(|p| i32::try_from(p).ok()));
        let (mut stdin, mut stdout, mut stderr) = match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
            (Some(i), Some(o), Some(e)) => (i, o, e),
            _ => return Err(Gone::Failed("ssh could not be started")),
        };
        let talk = async {
            let send = async {
                // A server that closes early has its say in the exit status.
                let _ = stdin.write_all(&input).await;
                drop(stdin);
            };
            let answer = async {
                let (out, whole) = read_capped(&mut stdout, max).await.map_err(|_| Gone::Failed("the answer broke off"))?;
                if !whole {
                    return Err(Gone::TooBig);
                }
                Ok(out)
            };
            let error = async {
                let kept = read_capped(&mut stderr, 8192).await.map(|k| k.0).unwrap_or_default();
                let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
                Ok::<_, Gone>(kept)
            };
            // An answer that is too long ends the connection at once.
            let sent = async {
                send.await;
                Ok::<_, Gone>(())
            };
            let ((), out, error) = tokio::try_join!(sent, answer, error)?;
            let status = child.wait().await.map_err(|_| Gone::Failed("ssh could not be waited for"))?;
            group.0 = None;
            match status.code() {
                Some(255) => Err(Gone::Failed(said_by_ssh(&error))),
                Some(status) => Ok(Answer { status, out }),
                None => Err(Gone::Failed("ssh ended without an answer")),
            }
        };
        tokio::time::timeout(self.time, talk).await.unwrap_or(Err(Gone::Failed(TOOK_TOO_LONG)))
    }
}
