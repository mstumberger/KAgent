//! The line to the client of a live session (api.md section 5): it is watched while the engine waits for its server too, so a client that
//! is gone ends the session at any moment and its place is free again.

use std::collections::VecDeque;
use std::future::Future;

use futures::StreamExt;

use super::peer::{Peer, PeerMsg};

/// So many messages wait for the connection; the oldest goes for a new one.
const KEPT: usize = 64;

pub(super) struct Line {
    peer: Peer,
    kept: VecDeque<PeerMsg>,
}

impl Line {
    pub(super) fn new(peer: Peer) -> Self {
        Self { peer, kept: VecDeque::new() }
    }

    /// The next message: first what came while the engine waited. `None`: the client is gone. Nothing is lost when this is dropped.
    pub(super) async fn next(&mut self) -> Option<PeerMsg> {
        match self.kept.pop_front() {
            Some(m) => Some(m),
            None => self.peer.next().await,
        }
    }

    /// What `work` gives, or `None` as soon as the client is gone; `work` is dropped then. Audio of the meantime is dropped: sent on after
    /// the wait it would be old speech in a burst.
    pub(super) async fn during<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                done = &mut work => return Some(done),
                m = self.peer.next() => match m {
                    Some(PeerMsg::Stop | PeerMsg::Closed) | None => return None,
                    Some(PeerMsg::Audio(_)) => {}
                    Some(m) => {
                        if self.kept.len() == KEPT {
                            self.kept.pop_front();
                        }
                        self.kept.push_back(m);
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::channel::mpsc;
    use std::time::Duration;

    fn line() -> (mpsc::UnboundedSender<PeerMsg>, Line) {
        let (tx, rx) = mpsc::unbounded();
        (tx, Line::new(rx.boxed()))
    }

    #[tokio::test]
    async fn a_client_that_is_gone_ends_the_wait() {
        for last in [Some(PeerMsg::Stop), Some(PeerMsg::Closed), None] {
            let (tx, mut line) = line();
            tx.unbounded_send(PeerMsg::Audio(vec![1])).unwrap();
            if let Some(m) = last.clone() {
                tx.unbounded_send(m).unwrap();
            }
            let _open = last.is_some().then_some(tx);
            let waited = tokio::time::timeout(Duration::from_secs(10), line.during(std::future::pending::<()>()));
            assert_eq!(waited.await.expect("the wait ends"), None, "{last:?}");
        }
    }

    #[tokio::test]
    async fn a_client_that_stays_loses_only_its_audio() {
        let (tx, mut line) = line();
        let text = |n: usize| PeerMsg::Text(n.to_string());
        for n in 0..KEPT + 3 {
            tx.unbounded_send(PeerMsg::Audio(vec![1])).unwrap();
            tx.unbounded_send(text(n)).unwrap();
        }
        assert_eq!(line.during(tokio::time::sleep(Duration::from_millis(200))).await, Some(()));
        tx.unbounded_send(PeerMsg::Audio(vec![2])).unwrap();
        for n in 3..KEPT + 3 {
            assert_eq!(line.next().await, Some(text(n)), "in their order, the last {KEPT}");
        }
        assert_eq!(line.next().await, Some(PeerMsg::Audio(vec![2])), "and what is said after the wait");
    }
}
