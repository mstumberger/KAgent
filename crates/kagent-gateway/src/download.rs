//! `GET /gateway/version` and `GET /gateway/apk` (remote.md section 8.5), for a device that was let in.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{ready, Context, Poll};

use http_body_util::Full;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper::{HeaderMap, Response, StatusCode};
use serde_json::json;
use tokio::sync::OwnedSemaphorePermit;
use tokio::task::{spawn_blocking, JoinHandle};
use tokio::time::Instant;

use crate::answer::{answer, refuse, Refused};
use crate::apk::{Apk, Offer};
use crate::body::Source;
use crate::sessions::Presence;
use crate::target::Way;

/// The lowest version code of the app that works with this Gateway.
pub const MIN_APP: u32 = 1;
const NO_UPDATE: Refused = Refused::new(StatusCode::NOT_FOUND, "not_found", "no app update is offered");
/// Read and sent at once.
const PIECE: u64 = 256 * 1024;

/// An answer of the Gateway's own, and the place it takes until it is over.
pub struct Own {
    pub answer: Response<Source>,
    pub place: Option<OwnedSemaphorePermit>,
}

impl From<Response<Full<Bytes>>> for Own {
    fn from(answer: Response<Full<Bytes>>) -> Self {
        Self { answer: answer.map(Source::Here), place: None }
    }
}

pub fn version(offer: &Offer) -> Own {
    let apk = offer.apk().map(|a| &a.described);
    answer(StatusCode::OK, &json!({"commit": crate::COMMIT, "daemonVersion": env!("CARGO_PKG_VERSION"), "minApp": MIN_APP, "apk": apk})).into()
}

/// What a request wants of a file.
#[derive(Debug, PartialEq, Eq)]
enum Wanted {
    Whole,
    /// From the first to before the second.
    Part(u64, u64),
    /// Nothing that is there.
    Past,
}

/// One range or the whole file: a header that says anything else is as if it were not there (RFC 9110 section 14.2).
fn wanted(headers: &HeaderMap, etag: &str, size: u64) -> Wanted {
    if headers.get_all(header::IF_RANGE).iter().any(|v| v != etag) {
        return Wanted::Whole;
    }
    let mut ranges = headers.get_all(header::RANGE).iter();
    let (Some(range), None) = (ranges.next(), ranges.next()) else { return Wanted::Whole };
    let Some((from, to)) = range.to_str().ok().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-')) else { return Wanted::Whole };
    let number = |text: &str| text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<u64>().ok()).flatten();
    match (number(from), number(to)) {
        (Some(from), Some(to)) if to < from => Wanted::Whole,
        (Some(from), _) if from >= size && (to.is_empty() || number(to).is_some()) => Wanted::Past,
        (Some(from), Some(to)) => Wanted::Part(from, to.min(size - 1) + 1),
        (Some(from), None) if to.is_empty() => Wanted::Part(from, size),
        (None, Some(0)) if from.is_empty() => Wanted::Past,
        (None, Some(last)) if from.is_empty() => Wanted::Part(size - last.min(size), size),
        _ => Wanted::Whole,
    }
}

fn text(value: String) -> HeaderValue {
    HeaderValue::from_str(&value).expect("digits and hex")
}

pub fn apk(offer: &Offer, headers: &HeaderMap, presence: &Presence) -> Own {
    let Some(apk) = offer.apk() else { return NO_UPDATE.response().into() };
    let size = apk.described.bytes;
    let etag = format!("\"{}\"", apk.described.sha256);
    let (status, from, to) = match wanted(headers, &etag, size) {
        Wanted::Whole => (StatusCode::OK, 0, size),
        Wanted::Part(from, to) => (StatusCode::PARTIAL_CONTENT, from, to),
        Wanted::Past => {
            let mut none = refuse(StatusCode::RANGE_NOT_SATISFIABLE, "range_not_satisfiable", "the range begins past the end of the file");
            none.headers_mut().insert(header::CONTENT_RANGE, text(format!("bytes */{size}")));
            return none.into();
        }
    };
    let place = match presence.quota().place(Way::Own, false) {
        Ok(place) => place,
        Err(why) => return why.response().into(),
    };
    if let Err(wait) = offer.begin(presence.device(), Instant::now()) {
        let mut later = refuse(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many downloads of the app: try again later");
        later.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(wait.as_secs() + 1));
        return later.into();
    }
    presence.downloads(apk.described.version_code, to - from);
    let mut answer = Response::new(Source::File(Stream { apk: apk.clone(), at: from, end: to, reading: None }));
    *answer.status_mut() = status;
    let h = answer.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/vnd.android.package-archive"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(to - from));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::ETAG, text(etag));
    if status == StatusCode::PARTIAL_CONTENT {
        h.insert(header::CONTENT_RANGE, text(format!("bytes {from}-{}/{size}", to - 1)));
    }
    Own { answer, place: Some(place) }
}

/// The bytes of the APK, a piece at a time: the next is read when the phone took the one before.
pub struct Stream {
    apk: Arc<Apk>,
    at: u64,
    end: u64,
    reading: Option<JoinHandle<std::io::Result<Bytes>>>,
}

impl Body for Stream {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let me = &mut *self;
        if me.at >= me.end {
            return Poll::Ready(None);
        }
        let (apk, at, length) = (&me.apk, me.at, PIECE.min(me.end - me.at));
        let reading = me.reading.get_or_insert_with(|| {
            let apk = apk.clone();
            spawn_blocking(move || apk.piece(at, length as usize))
        });
        let read = ready!(Pin::new(reading).poll(cx));
        me.reading = None;
        Poll::Ready(Some(read.map_err(std::io::Error::other).flatten().map(|piece| {
            me.at += length;
            Frame::data(piece)
        })))
    }

    fn is_end_stream(&self) -> bool {
        self.at >= self.end
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.end - self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_one_part_of_the_file_or_nothing_that_was_asked() {
        let of = |ranges: &[&str], if_range: Option<&str>| {
            let mut h = HeaderMap::new();
            for r in ranges {
                h.append(header::RANGE, HeaderValue::from_str(r).unwrap());
            }
            if let Some(v) = if_range {
                h.insert(header::IF_RANGE, HeaderValue::from_str(v).unwrap());
            }
            wanted(&h, "\"e\"", 10)
        };
        for (range, want) in [
            ("bytes=0-0", Wanted::Part(0, 1)),
            ("bytes=3-", Wanted::Part(3, 10)),
            ("bytes=3-5", Wanted::Part(3, 6)),
            ("bytes=9-18446744073709551615", Wanted::Part(9, 10)),
            ("bytes=-4", Wanted::Part(6, 10)),
            ("bytes=-99", Wanted::Part(0, 10)),
            ("bytes=10-", Wanted::Past),
            ("bytes=10-12", Wanted::Past),
            ("bytes=-0", Wanted::Past),
        ] {
            assert_eq!(of(&[range], None), want, "{range}");
        }
        for other in ["bytes=5-3", "bytes=-", "bytes=", "bytes=0-1,3-4", "bytes=+1-2", "bytes= 1-2", "bytes=1-x", "bytes=99-x", "bytes=x-1", "items=0-1", "bytes=99999999999999999999-", "bytes=--1"] {
            assert_eq!(of(&[other], None), Wanted::Whole, "{other}");
        }
        assert_eq!(of(&["bytes=0-1", "bytes=0-1"], None), Wanted::Whole);
        assert_eq!(of(&["bytes=0-1"], Some("\"e\"")), Wanted::Part(0, 2));
        assert_eq!(of(&["bytes=0-1"], Some("\"other\"")), Wanted::Whole, "another file than the one that broke off");
    }
}
