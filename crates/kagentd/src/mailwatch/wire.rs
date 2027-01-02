//! The connection to the mail server (mail-watch.md sections 2 and 3): TLS from the first byte, the certificate checked for the host's
//! name against the daemon's roots, and a reader that never takes more than it was told to: a line of at most 8 KiB, a block of exactly
//! the bytes that were announced and allowed.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

use super::Account;

/// How long reaching the server and the TLS handshake may take together: a server that accepts and then says nothing ends here.
pub const CONNECT_MOST: Duration = Duration::from_secs(30);
pub const CONNECT_SLOW: &str = "the server did not finish the encrypted connection in time";

/// The longest line the server may send.
pub const MAX_LINE: usize = 8 * 1024;

/// Where a connection goes. The daemon's: the host's own addresses and the web's roots.
#[derive(Clone, Default)]
pub struct Dial {
    /// A test's root certificate in place of the web's.
    root: Option<Vec<u8>>,
    /// A test's server on this machine in place of the host's address; the certificate is still checked for the host's name.
    to: Option<SocketAddr>,
    /// A test's shorter limit in place of `CONNECT_MOST`.
    most: Option<Duration>,
}

impl Dial {
    #[cfg(test)]
    pub fn test(root: Vec<u8>, to: SocketAddr) -> Self {
        Self { root: Some(root), to: Some(to), most: None }
    }

    #[cfg(test)]
    pub fn within(mut self, most: Duration) -> Self {
        self.most = Some(most);
        self
    }

    fn roots(&self) -> Result<RootCertStore, String> {
        let mut roots = RootCertStore::empty();
        match &self.root {
            Some(der) => roots.add(CertificateDer::from(der.clone())).map_err(|_| "a root certificate cannot be read")?,
            None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        }
        Ok(roots)
    }

    /// Connect and finish the TLS handshake. The error is a fixed sentence or the system's; it holds no user name.
    pub async fn connect(&self, account: &Account) -> Result<Wire<tokio_rustls::client::TlsStream<TcpStream>>, String> {
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string())?.with_root_certificates(self.roots()?).with_no_client_auth();
        let name = ServerName::try_from(account.host.clone()).map_err(|_| "the server's name cannot be used")?;
        let reach = async {
            let tcp = match self.to {
                Some(to) => TcpStream::connect(to).await,
                None => TcpStream::connect((account.host.as_str(), account.port)).await,
            };
            let tcp = tcp.map_err(|e| format!("the server cannot be reached: {e}"))?;
            TlsConnector::from(Arc::new(config)).connect(name, tcp).await.map_err(|e| format!("the encrypted connection failed: {e}"))
        };
        // One limit for both: the commands after it have their own (`imap.rs`).
        let tls = tokio::time::timeout(self.most.unwrap_or(CONNECT_MOST), reach).await.map_err(|_| CONNECT_SLOW.to_string())??;
        Ok(Wire::new(tls))
    }
}

/// The two directions of a connection, read with limits.
pub struct Wire<S> {
    stream: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    pub fn new(stream: S) -> Self {
        Self { stream: BufReader::new(stream) }
    }

    /// One line without its end. A line over `MAX_LINE`, or a connection that closed, is an error.
    pub async fn line(&mut self) -> Result<Vec<u8>, String> {
        let mut line = Vec::new();
        loop {
            let byte = self.stream.read_u8().await.map_err(|_| "the server closed the connection")?;
            if byte == b'\n' {
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(line);
            }
            if line.len() >= MAX_LINE {
                return Err("the server sent a line that is too long".into());
            }
            line.push(byte);
        }
    }

    /// Exactly `n` bytes.
    pub async fn block(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut block = vec![0; n];
        self.stream.read_exact(&mut block).await.map_err(|_| "the server closed the connection")?;
        Ok(block)
    }

    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let stream = self.stream.get_mut();
        stream.write_all(bytes).await.map_err(|_| "the connection broke while sending")?;
        stream.flush().await.map_err(|_| "the connection broke while sending".to_string())
    }
}
