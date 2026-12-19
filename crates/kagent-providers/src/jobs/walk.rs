//! Reading an interaction from the answer kept on disk: the JSON is walked once, and every string under a key `data` (the base64 of a
//! result) is decoded in pieces straight into a file of the sink instead of being kept. The JSON reader holds the base64 text of one result
//! while it is decoded (at most the answer cap); the decoded bytes are never held whole.
//! The rest of the answer is small and becomes a `serde_json::Value` with `{"$file": n, "bytes": size}` where each `data` was. Then the
//! interaction's status, its result and its block code are read from that value. Shapes are FROM DOCUMENTATION, NOT RECORDED.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::PathBuf;

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::{alphabet, Engine};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::{block_code, clean_text, JobError, JobKind, Poll, Sink};

/// At most this many `data` strings in one answer.
pub(super) const MAX_PIECES: usize = 8;
/// Base64 characters decoded at a time (a multiple of 4).
const CHUNK: usize = 64 * 1024;

const PADDED: GeneralPurposeConfig = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
const STANDARD: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, PADDED);
const URL_SAFE: GeneralPurpose = GeneralPurpose::new(&alphabet::URL_SAFE, PADDED);

struct Ctx<'a> {
    sink: &'a Sink,
    used: Cell<u64>,
    pieces: RefCell<Vec<(PathBuf, u64)>>,
    err: RefCell<Option<JobError>>,
}

impl Ctx<'_> {
    /// Decodes `b64` into the next piece file; `None` (and the error kept) when it is not base64, too many or too large.
    fn decode(&self, b64: &str) -> Option<Value> {
        let n = self.pieces.borrow().len();
        if n >= MAX_PIECES {
            *self.err.borrow_mut() = Some(JobError::Other("the answer holds too many results".into()));
            return None;
        }
        let path = self.sink.piece(n);
        let engine = if b64.bytes().take(CHUNK).any(|b| b == b'-' || b == b'_') { &URL_SAFE } else { &STANDARD };
        let written = (|| -> Result<u64, JobError> {
            let mut f = File::create(&path).map_err(|e| JobError::Other(format!("the download could not be written: {e}")))?;
            let mut buf: Vec<u8> = Vec::with_capacity(CHUNK);
            let mut total = 0u64;
            let mut flush = |buf: &mut Vec<u8>, total: &mut u64| -> Result<(), JobError> {
                let bytes = engine.decode(&buf[..]).map_err(|_| JobError::Other("a result of the answer is not valid base64".into()))?;
                *total += bytes.len() as u64;
                if self.used.get() + *total > self.sink.max_decoded {
                    return Err(JobError::TooLarge(self.sink.max_decoded));
                }
                f.write_all(&bytes).map_err(|e| JobError::Other(format!("the download could not be written: {e}")))?;
                buf.clear();
                Ok(())
            };
            for b in b64.bytes().filter(|b| !b.is_ascii_whitespace()) {
                buf.push(b);
                if buf.len() == CHUNK {
                    flush(&mut buf, &mut total)?;
                }
            }
            if !buf.is_empty() {
                flush(&mut buf, &mut total)?;
            }
            Ok(total)
        })();
        match written {
            Ok(bytes) => {
                self.used.set(self.used.get() + bytes);
                self.pieces.borrow_mut().push((path, bytes));
                Some(serde_json::json!({"$file": n, "bytes": bytes}))
            }
            Err(e) => {
                super::remove(&path);
                // A `data` that is not base64 is not a result: kept as a short string, and the answer is read on.
                if matches!(&e, JobError::Other(why) if why.contains("base64")) {
                    return Some(Value::String(b64.chars().take(200).collect()));
                }
                *self.err.borrow_mut() = Some(e);
                None
            }
        }
    }
}

struct ValueSeed<'c, 'a>(&'c Ctx<'a>, bool);

impl<'de> DeserializeSeed<'de> for ValueSeed<'_, '_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(ValueVisitor(self.0, self.1))
    }
}

/// `.1`: this value is under a key `data`.
struct ValueVisitor<'c, 'a>(&'c Ctx<'a>, bool);

impl<'de> Visitor<'de> for ValueVisitor<'_, '_> {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::from(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::from(v))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null))
    }
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Value, E> {
        if self.1 {
            return self.0.decode(v).ok_or_else(|| E::custom("stop"));
        }
        // A long string that is not a result is not kept whole: nothing reads past 4000 characters of it.
        Ok(Value::String(v.chars().take(4000).collect()))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element_seed(ValueSeed(self.0, false))? {
            out.push(v);
        }
        Ok(Value::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        while let Some(k) = map.next_key::<String>()? {
            let v = map.next_value_seed(ValueSeed(self.0, k == "data"))?;
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }
}

/// The answer in `sink.body()` as a value, its `data` strings decoded into the piece files `(path, bytes)` in order.
pub(super) fn read_body(sink: &Sink) -> Result<(Value, Vec<(PathBuf, u64)>), JobError> {
    let ctx = Ctx { sink, used: Cell::new(0), pieces: RefCell::new(Vec::new()), err: RefCell::new(None) };
    let file = File::open(sink.body()).map_err(|e| JobError::Other(format!("the download could not be read: {e}")))?;
    let mut de = serde_json::Deserializer::from_reader(BufReader::with_capacity(256 * 1024, file));
    let parsed = ValueSeed(&ctx, false).deserialize(&mut de).and_then(|v| de.end().map(|()| v));
    let pieces = ctx.pieces.into_inner();
    match (parsed, ctx.err.into_inner()) {
        (Ok(v), None) => Ok((v, pieces)),
        (_, Some(e)) => {
            pieces.iter().for_each(|(p, _)| super::remove(p));
            Err(e)
        }
        (Err(_), None) => {
            pieces.iter().for_each(|(p, _)| super::remove(p));
            Err(JobError::Other("the answer is not JSON".into()))
        }
    }
}

/// Every object of `v` that holds a decoded `data`: `(its mime_type, the key it sits under, the piece number)`.
fn results(v: &Value, under: &str, out: &mut Vec<(Option<String>, String, usize)>) {
    match v {
        Value::Object(m) => {
            if let Some(n) = m.get("data").and_then(|d| d.get("$file")).and_then(Value::as_u64) {
                let mime = m.get("mime_type").or_else(|| m.get("mimeType")).and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase());
                out.push((mime, under.to_string(), n as usize));
            }
            for (k, child) in m {
                results(child, k, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|child| results(child, under, out)),
        _ => {}
    }
}

/// A block code anywhere in the strings of `v` (Lyria's lowercase codes; where they sit is not said).
fn any_block(v: &Value) -> Option<&'static str> {
    match v {
        Value::String(s) => BLOCKS_EXACT.iter().copied().find(|c| s.trim() == *c),
        Value::Object(m) => m.values().find_map(any_block),
        Value::Array(a) => a.iter().find_map(any_block),
        _ => None,
    }
}

const BLOCKS_EXACT: [&str; 5] = super::BLOCK_CODES;

/// The first of `errors[]`: its code and message, cleaned.
fn first_error(v: &Value, secret: &str) -> Option<(String, String)> {
    let e = v.get("errors")?.as_array()?.first()?;
    let code = e.get("code").map(|c| c.as_str().map(str::to_string).unwrap_or_else(|| c.to_string())).unwrap_or_default();
    let message = e.get("message").and_then(Value::as_str).unwrap_or("");
    Some((clean_text(&code, secret), clean_text(message, secret)))
}

/// Where the interaction `v` is. The result that fits `kind` is renamed to `sink.part()`; every other piece is removed.
pub(super) fn interpret(v: &Value, pieces: Vec<(PathBuf, u64)>, kind: JobKind, sink: &Sink, secret: &str) -> Poll {
    let status = v.get("status").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let mut found = Vec::new();
    results(v, "", &mut found);
    let pick = found.iter().find(|(mime, under, _)| match kind {
        JobKind::Video => mime.as_deref().is_some_and(|m| m.starts_with("video/")),
        JobKind::Music => mime.as_deref().is_some_and(|m| m.starts_with("audio/")) || (mime.is_none() && under.contains("audio")),
    });
    let chosen = pick.and_then(|(mime, _, n)| pieces.get(*n).map(|(p, b)| (mime.clone().unwrap_or_else(|| "audio/mpeg".into()), p.clone(), *b)));
    let mut out = None;
    if status == "completed" {
        if let Some((mime, path, bytes)) = chosen {
            if std::fs::rename(&path, sink.part()).is_ok() {
                out = Some(Poll::Done { mime: clean_text(&mime, secret), file: sink.part(), bytes });
            }
        }
    }
    pieces.iter().for_each(|(p, _)| super::remove(p));
    if let Some(done) = out {
        return done;
    }
    let block = first_error(v, secret).and_then(|(code, _)| block_code(&code)).or_else(|| any_block(v));
    match status.as_str() {
        "in_progress" => Poll::Running,
        "cancelled" => Poll::Cancelled,
        "completed" | "failed" | "incomplete" | "requires_action" | "requires_continuation" => match block {
            Some(code) => Poll::Blocked { code: code.into() },
            None => {
                let (code, message) = first_error(v, secret).unwrap_or_else(|| match status.as_str() {
                    "completed" => ("no_output".into(), format!("the answer held no {}", kind.as_str())),
                    "failed" => ("failed".into(), "the provider gave no reason".into()),
                    other => (other.to_string(), "the job asks for something KAgent does not do".into()),
                });
                Poll::Failed { code, message }
            }
        },
        "" => Poll::Failed { code: "no_status".into(), message: "the answer is not an interaction".into() },
        // A state the documentation does not name: still running; the deadline ends it.
        _ => Poll::Running,
    }
}
