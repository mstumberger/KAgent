//! The two WebSockets of a phone (remote.md sections 6.6 and 8.3). After the daemon took the upgrade the bytes go both ways as they are;
//! the frames of the phone are only measured. The socket ends with either side, with the device and with the control connection.

use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use tokio::io::{split, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::line::SLOW;

/// The most bytes of one message from the phone.
pub const MOST_MESSAGE: u64 = 1024 * 1024;
/// A close frame of a server: 1009, "message too big".
const TOO_BIG: [u8; 4] = [0x88, 2, 0x03, 0xf1];
const PIECE: usize = 16 * 1024;

/// Both ends of a socket the daemon took, and what lives as long as it.
pub struct Socket<H> {
    pub phone: OnUpgrade,
    pub daemon: OnUpgrade,
    pub held: H,
}

/// Where in a stream of frames (RFC 6455 section 5.2) the next byte is.
#[derive(Default)]
struct Frames {
    /// The head of the frame that is arriving.
    head: Vec<u8>,
    /// Bytes of its content still to come.
    left: u64,
    /// The size of the message so far, its fragments together.
    message: u64,
}

impl Frames {
    fn between(&self) -> bool {
        self.head.is_empty() && self.left == 0
    }

    /// Go on by one step: how many bytes of `bytes` belong to the frame that is here. `Err`: the message is larger than `most`.
    fn step(&mut self, bytes: &[u8], most: u64) -> Result<usize, ()> {
        if self.left > 0 {
            let n = self.left.min(bytes.len() as u64);
            self.left -= n;
            return Ok(n as usize);
        }
        let Some(byte) = bytes.first() else { return Ok(0) };
        self.head.push(*byte);
        let Some(second) = self.head.get(1) else { return Ok(1) };
        let extended = match second & 0x7f {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        let mask = if second & 0x80 != 0 { 4 } else { 0 };
        if self.head.len() < 2 + extended + mask {
            return Ok(1);
        }
        let size = match extended {
            0 => u64::from(second & 0x7f),
            _ => self.head[2..2 + extended].iter().fold(0, |n, b| n << 8 | u64::from(*b)),
        };
        // A control frame may come between two fragments and is no part of the message.
        if self.head[0] & 0x08 == 0 {
            let before = if self.head[0] & 0x0f == 0 { self.message } else { 0 };
            self.message = before.saturating_add(size);
            if self.message > most {
                return Err(());
            }
        }
        self.left = size;
        self.head.clear();
        Ok(1)
    }

    /// Follow `bytes`; how many of them are whole frames or belong to one that is allowed.
    fn follow(&mut self, bytes: &[u8], most: u64) -> Result<(), ()> {
        let mut at = 0;
        while at < bytes.len() {
            at += self.step(&bytes[at..], most)?;
        }
        Ok(())
    }

    /// How many of `bytes` end the frame that is here.
    fn rest(&mut self, bytes: &[u8]) -> usize {
        let mut at = 0;
        while at < bytes.len() && !self.between() {
            at += self.step(&bytes[at..], u64::MAX).unwrap_or(bytes.len());
        }
        at
    }
}

impl<H> Socket<H> {
    pub async fn carry(self) {
        let both = async { tokio::try_join!(self.phone, self.daemon) };
        let Ok(Ok((phone, daemon))) = timeout(SLOW, both).await else { return };
        let open = |io: Upgraded| TokioIo::new(io);
        relay(open(phone), open(daemon)).await;
        drop(self.held);
    }
}

/// Carry bytes both ways until one side ends or the phone sends a message that is too large.
async fn relay(phone: impl AsyncRead + AsyncWrite, daemon: impl AsyncRead + AsyncWrite) {
    let ((mut from_phone, mut to_phone), (mut from_daemon, mut to_daemon)) = (split(phone), split(daemon));
    let (too_big, mut stop) = oneshot::channel::<()>();
    let up = async {
        let (mut frames, mut buf) = (Frames::default(), vec![0u8; PIECE]);
        while let Ok(n @ 1..) = from_phone.read(&mut buf).await {
            if frames.follow(&buf[..n], MOST_MESSAGE).is_err() {
                // The other half says it to the phone and ends the socket.
                let _ = too_big.send(());
                return std::future::pending().await;
            }
            if to_daemon.write_all(&buf[..n]).await.is_err() {
                return;
            }
        }
    };
    let down = async {
        let (mut frames, mut buf) = (Frames::default(), vec![0u8; PIECE]);
        let mut stopped = false;
        loop {
            // A close frame goes out between two frames of the daemon, never into one.
            if stopped && frames.between() {
                let _ = to_phone.write_all(&TOO_BIG).await;
                break;
            }
            let n = tokio::select! {
                biased;
                word = &mut stop, if !stopped => {
                    // Without a word the other half has ended, and this one is dropped with it.
                    stopped = word.is_ok();
                    continue;
                }
                got = from_daemon.read(&mut buf) => match got {
                    Ok(n @ 1..) => n,
                    _ => break,
                },
            };
            let send = if stopped { frames.rest(&buf[..n]) } else { n };
            if !stopped && frames.follow(&buf[..n], u64::MAX).is_err() || to_phone.write_all(&buf[..send]).await.is_err() {
                return;
            }
        }
        let _ = timeout(SLOW, to_phone.shutdown()).await;
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{duplex, DuplexStream};
    use tokio::task::JoinHandle;

    use super::*;

    /// A frame of a phone: masked with zeros, so its content is readable.
    fn frame(first: u8, size: usize) -> Vec<u8> {
        let mut f = vec![first];
        match size {
            0..=125 => f.push(0x80 | size as u8),
            126..=65535 => f.extend([&[0xfe][..], &(size as u16).to_be_bytes()].concat()),
            _ => f.extend([&[0xff][..], &(size as u64).to_be_bytes()].concat()),
        }
        f.extend([0; 4]);
        f.resize(f.len() + size, b'x');
        f
    }

    const MOST: usize = MOST_MESSAGE as usize;

    #[test]
    fn a_message_is_measured_over_its_fragments_and_however_it_arrives() {
        let size = |frames: &[Vec<u8>], piece: usize| {
            let all = frames.concat();
            let mut f = Frames::default();
            let fine = all.chunks(piece).all(|c| f.follow(c, MOST_MESSAGE).is_ok());
            assert!(!fine || f.between(), "it ends between two frames");
            fine
        };
        for piece in [1, 7, PIECE, usize::MAX] {
            assert!(size(&[frame(0x81, 0), frame(0x82, 125), frame(0x81, 126), frame(0x81, 65535), frame(0x81, 65536), frame(0x81, MOST)], piece));
            assert!(!size(&[frame(0x81, MOST + 1)], piece));
            assert!(size(&[frame(0x01, MOST - 1), frame(0x89, 100), frame(0x80, 1), frame(0x81, 5)], piece), "a ping between them is none");
            assert!(!size(&[frame(0x01, MOST - 1), frame(0x89, 0), frame(0x80, 2)], piece));
        }
        let huge = [&[0x81, 0xff][..], &[0xff; 8], &[0; 4]].concat();
        assert!(!size(&[frame(0x01, 10), [&[0x80, 0xff][..], &[0xff; 8], &[0; 4]].concat()], 3) && !size(&[huge], 1), "no number runs over");
    }

    fn pair() -> (DuplexStream, DuplexStream, JoinHandle<()>) {
        let ((phone, a), (daemon, b)) = (duplex(64 * 1024), duplex(64 * 1024));
        (phone, daemon, tokio::spawn(relay(a, b)))
    }

    #[tokio::test]
    async fn bytes_pass_both_ways_as_they_are_and_an_end_ends_both() {
        let (mut phone, mut daemon, task) = pair();
        let up = [frame(0x01, 300), frame(0x8a, 3), frame(0x80, 2)].concat();
        phone.write_all(&up).await.unwrap();
        let mut got = vec![0; up.len()];
        daemon.read_exact(&mut got).await.unwrap();
        assert_eq!(got, up);
        let down = [0x89, 0, 0x81, 2, b'h', b'i'];
        daemon.write_all(&down).await.unwrap();
        let mut got = [0; 6];
        phone.read_exact(&mut got).await.unwrap();
        assert_eq!(got, down);
        drop(phone);
        assert_eq!(daemon.read(&mut [0; 8]).await.unwrap(), 0);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn a_message_that_is_too_large_is_1009_between_two_frames() {
        let (mut phone, mut daemon, task) = pair();
        // The daemon is in the middle of a frame of 4 bytes.
        daemon.write_all(&[0x81, 4, b'a']).await.unwrap();
        phone.read_exact(&mut [0; 3]).await.unwrap();
        phone.write_all(&frame(0x81, MOST + 1)[..14]).await.unwrap();
        daemon.write_all(&[b'b', b'c', b'd', 0x81, 1, b'z']).await.unwrap();
        let mut got = Vec::new();
        phone.read_to_end(&mut got).await.unwrap();
        assert!(got == [b'b', b'c', b'd', 0x88, 2, 0x03, 0xf1] || got == [b'b', b'c', b'd', 0x81, 1, b'z', 0x88, 2, 0x03, 0xf1], "{got:?}");
        let mut seen = Vec::new();
        daemon.read_to_end(&mut seen).await.unwrap();
        assert!(seen.is_empty(), "nothing of it reaches the daemon");
        task.await.unwrap();
    }
}
