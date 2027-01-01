//! One process environment into the few facts the signs on this PC need (security-checks.md section 19.7 H3; security work). The
//! environment is full of secrets: this is the only function that sees its bytes. It takes them, keeps names of fixed lists, the path of
//! a certificate variable and a count, and drops the rest before it returns. It has no error to carry a byte out in.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// Set means: there, with a value that is not empty.
pub const PROXY_VARS: [&str; 6] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"];
pub const CERT_VARS: [&str; 5] = ["SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE", "GIT_SSL_CAINFO"];
/// A longer value is no path.
const PATH_MAX: usize = 4096;

/// What is kept of one environment. No `Debug`: the paths are told only as section 19.7 H6 says.
#[derive(Default)]
pub struct EnvSigns {
    /// Names of `PROXY_VARS`.
    pub proxies: Vec<&'static str>,
    /// A name of `CERT_VARS` and its value, when that is an absolute path.
    pub certs: Vec<(&'static str, PathBuf)>,
    /// How many variable names begin with each of the prefixes asked about.
    pub prefixed: Vec<usize>,
}

/// `environ` is the file's bytes; `cut` says they end before the file did, so the last entry is not whole and is not read.
pub fn signs_of(mut environ: Vec<u8>, cut: bool, prefixes: &[&str]) -> EnvSigns {
    if cut {
        let whole = environ.iter().rposition(|b| *b == 0).map_or(0, |at| at + 1);
        environ.truncate(whole);
    }
    let mut out = EnvSigns { prefixed: vec![0; prefixes.len()], ..Default::default() };
    for entry in environ.split(|b| *b == 0) {
        let Some(at) = entry.iter().position(|b| *b == b'=') else { continue };
        let (name, value) = (&entry[..at], &entry[at + 1..]);
        for (count, prefix) in out.prefixed.iter_mut().zip(prefixes) {
            *count += usize::from(name.starts_with(prefix.as_bytes()));
        }
        if let Some(proxy) = PROXY_VARS.iter().find(|p| p.as_bytes() == name) {
            if !value.is_empty() && !out.proxies.contains(proxy) {
                out.proxies.push(proxy);
            }
        } else if let Some(cert) = CERT_VARS.iter().find(|c| c.as_bytes() == name) {
            // The first one counts, as for the program itself.
            if value.first() == Some(&b'/') && value.len() <= PATH_MAX && !out.certs.iter().any(|c| c.0 == *cert) {
                out.certs.push((cert, PathBuf::from(OsString::from_vec(value.to_vec()))));
            }
        }
    }
    out
}
