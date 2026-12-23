//! The header of a GGUF file (local-models.md section 9): architecture, name, size label,
//! quantisation, context length, blocks, experts, parameter count and whether the file has a chat
//! template. A pure parser over the first bytes of the file; a truncated or wrong file is an error in
//! words, never a panic and never a failure of the whole list.

use std::io::Read;
use std::path::Path;

use serde::Serialize;

/// How much of a file is read for its header.
pub const READ_BYTES: u64 = 8 * 1024 * 1024;
/// A string longer than this is skipped (a chat template is longer than a name, not than this).
const MAX_STRING: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub version: u32,
    pub architecture: String,
    pub name: Option<String>,
    /// `general.size_label`, such as `30B-A3B`.
    pub size_label: Option<String>,
    /// `general.parameter_count`.
    pub parameters: Option<u64>,
    /// The quantisation as the file says (`Q4_K_M`), from `general.file_type`.
    pub quantisation: Option<String>,
    pub context_length: Option<u64>,
    pub block_count: Option<u64>,
    pub expert_count: Option<u64>,
    pub has_chat_template: bool,
    /// `split.no` of a shard of a split model: 0-based (llama.cpp writes it as a u16; section 13D.1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_no: Option<u64>,
    /// `split.count`: the number of shards of the set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_count: Option<u64>,
    /// The key table ended before the end of what was read (a huge tokenizer): later keys are unknown.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GgufError {
    NotGguf,
    Version(u32),
    Truncated,
    Bad(String),
}

impl std::fmt::Display for GgufError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotGguf => write!(f, "not a GGUF file (it does not start with GGUF)"),
            Self::Version(v) => write!(f, "GGUF version {v} is not supported (versions 2 and 3 are)"),
            Self::Truncated => write!(f, "the file ends before its header does (a download that did not finish?)"),
            Self::Bad(what) => write!(f, "the header is damaged: {what}"),
        }
    }
}

/// `general.file_type` (llama.cpp's `LLAMA_FTYPE`) as the name the Hub's files use.
pub fn file_type_name(n: u64) -> String {
    let name = match n {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        7 => "Q8_0",
        8 => "Q5_0",
        9 => "Q5_1",
        10 => "Q2_K",
        11 => "Q3_K_S",
        12 => "Q3_K_M",
        13 => "Q3_K_L",
        14 => "Q4_K_S",
        15 => "Q4_K_M",
        16 => "Q5_K_S",
        17 => "Q5_K_M",
        18 => "Q6_K",
        19 => "IQ2_XXS",
        20 => "IQ2_XS",
        21 => "Q2_K_S",
        22 => "IQ3_XS",
        23 => "IQ3_XXS",
        24 => "IQ1_S",
        25 => "IQ4_NL",
        26 => "IQ3_S",
        27 => "IQ3_M",
        28 => "IQ2_S",
        29 => "IQ2_M",
        30 => "IQ4_XS",
        31 => "IQ1_M",
        32 => "BF16",
        36 => "TQ1_0",
        37 => "TQ2_0",
        _ => return format!("type {n}"),
    };
    name.to_string()
}

enum Value {
    Uint(u64),
    Text(String),
    /// Anything else: skipped, not needed.
    Other,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: u64) -> Result<&'a [u8], GgufError> {
        let end = usize::try_from(n).ok().and_then(|n| self.at.checked_add(n)).ok_or(GgufError::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(GgufError::Truncated)?;
        self.at = end;
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32, GgufError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| GgufError::Truncated)?))
    }
    fn u64(&mut self) -> Result<u64, GgufError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| GgufError::Truncated)?))
    }
    /// A string: length, then bytes. Over the cap it is skipped and `None` comes back.
    fn string(&mut self) -> Result<Option<String>, GgufError> {
        let len = self.u64()?;
        let raw = self.take(len)?;
        Ok((len <= MAX_STRING).then(|| String::from_utf8_lossy(raw).into_owned()))
    }
}

/// The size in bytes of a fixed-width value type, or `None` for strings and arrays.
fn width(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn value(c: &mut Cursor<'_>, kind: u32) -> Result<Value, GgufError> {
    match kind {
        0 => Ok(Value::Uint(c.take(1)?[0] as u64)),
        2 => Ok(Value::Uint(u16::from_le_bytes(c.take(2)?.try_into().unwrap_or([0; 2])) as u64)),
        4 => Ok(Value::Uint(c.u32()? as u64)),
        10 => Ok(Value::Uint(c.u64()?)),
        8 => Ok(c.string()?.map(Value::Text).unwrap_or(Value::Other)),
        9 => {
            let inner = c.u32()?;
            let len = c.u64()?;
            if let Some(w) = width(inner) {
                c.take(len.checked_mul(w).ok_or_else(|| GgufError::Bad("an array that long".into()))?)?;
            } else if inner == 8 {
                for _ in 0..len {
                    let l = c.u64()?;
                    c.take(l)?;
                }
            } else {
                return Err(GgufError::Bad(format!("an array of type {inner}")));
            }
            Ok(Value::Other)
        }
        k => match width(k) {
            Some(w) => {
                c.take(w)?;
                Ok(Value::Other)
            }
            None => Err(GgufError::Bad(format!("a value of type {k}"))),
        },
    }
}

/// The header out of the first bytes of a file.
pub fn parse(bytes: &[u8]) -> Result<Header, GgufError> {
    if bytes.len() < 4 || &bytes[..4] != b"GGUF" {
        return Err(GgufError::NotGguf);
    }
    let mut c = Cursor { bytes, at: 4 };
    let version = c.u32()?;
    if !(2..=3).contains(&version) {
        return Err(GgufError::Version(version));
    }
    let _tensors = c.u64()?;
    let count = c.u64()?;
    let mut h = Header { version, ..Header::default() };
    let mut file_type: Option<u64> = None;
    for _ in 0..count.min(100_000) {
        let step = (|| {
            let key = c.string()?.ok_or_else(|| GgufError::Bad("a key that long".into()))?;
            let kind = c.u32()?;
            let v = value(&mut c, kind)?;
            Ok::<_, GgufError>((key, v))
        })();
        let (key, v) = match step {
            Ok(kv) => kv,
            // What came before is good; what follows is not read (a long tokenizer past the bytes read).
            Err(GgufError::Truncated) if !h.architecture.is_empty() => {
                h.partial = true;
                break;
            }
            Err(e) => return Err(e),
        };
        let arch = h.architecture.clone();
        let own = |name: &str| key == format!("{arch}.{name}");
        match (key.as_str(), v) {
            ("general.architecture", Value::Text(t)) => h.architecture = t,
            ("general.name", Value::Text(t)) => h.name = Some(t),
            ("general.size_label", Value::Text(t)) => h.size_label = Some(t),
            ("general.parameter_count", Value::Uint(n)) => h.parameters = Some(n),
            ("general.file_type", Value::Uint(n)) => file_type = Some(n),
            ("tokenizer.chat_template", _) => h.has_chat_template = true,
            ("split.no", Value::Uint(n)) => h.split_no = Some(n),
            ("split.count", Value::Uint(n)) => h.split_count = Some(n),
            (_, Value::Uint(n)) if !arch.is_empty() && own("context_length") => h.context_length = Some(n),
            (_, Value::Uint(n)) if !arch.is_empty() && own("block_count") => h.block_count = Some(n),
            (_, Value::Uint(n)) if !arch.is_empty() && own("expert_count") => h.expert_count = Some(n),
            _ => {}
        }
    }
    if h.architecture.is_empty() {
        return Err(if h.partial { GgufError::Truncated } else { GgufError::Bad("no general.architecture".into()) });
    }
    h.quantisation = file_type.map(file_type_name);
    Ok(h)
}

/// The header of the file at `path` (its first 8 MB are read).
pub fn read(path: &Path) -> Result<Header, GgufError> {
    let file = std::fs::File::open(path).map_err(|e| GgufError::Bad(format!("the file cannot be read ({e})")))?;
    read_from(file)
}

/// The header out of an open file (its first 8 MB, from where it stands).
pub fn read_from(file: impl Read) -> Result<Header, GgufError> {
    let mut bytes = Vec::new();
    file.take(READ_BYTES).read_to_end(&mut bytes).map_err(|e| GgufError::Bad(format!("the file cannot be read ({e})")))?;
    parse(&bytes)
}

/// A short size for a row: `30B` from the label or the parameter count.
pub fn size_text(h: &Header) -> Option<String> {
    if let Some(l) = &h.size_label {
        return Some(l.clone());
    }
    h.parameters.map(|p| if p >= 1_000_000_000 { format!("{:.1}B", p as f64 / 1e9) } else { format!("{}M", p / 1_000_000) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

    #[test]
    fn the_hand_made_file_reads() {
        let h = parse(TINY).unwrap();
        assert_eq!(h.version, 3);
        assert_eq!((h.architecture.as_str(), h.name.as_deref(), h.size_label.as_deref()), ("qwen3moe", Some("Tiny Test Coder"), Some("30B-A3B")));
        assert_eq!((h.quantisation.as_deref(), h.parameters, h.context_length, h.block_count, h.expert_count), (Some("Q4_K_M"), Some(30_532_122_624), Some(32768), Some(48), Some(128)));
        assert!(h.has_chat_template && !h.partial);
        assert_eq!(size_text(&h).as_deref(), Some("30B-A3B"));
    }

    #[test]
    fn a_file_cut_anywhere_never_panics() {
        for n in 0..TINY.len() {
            let r = parse(&TINY[..n]);
            // Cut after the architecture: what was read stays; before it: an error in words.
            if let Ok(h) = &r {
                assert_eq!(h.architecture, "qwen3moe", "cut at {n}");
            }
        }
        assert_eq!(parse(&TINY[..3]), Err(GgufError::NotGguf));
        assert_eq!(parse(&TINY[..10]), Err(GgufError::Truncated));
        assert_eq!(parse(&TINY[..40]), Err(GgufError::Truncated), "inside the first key");
        let cut = parse(&TINY[..300]).unwrap();
        assert!(cut.partial && cut.architecture == "qwen3moe" && cut.context_length == Some(32768), "{cut:?}");
        assert!(!cut.has_chat_template, "it comes after the cut");
    }

    #[test]
    fn a_wrong_file_is_told_so() {
        assert_eq!(parse(b"PK\x03\x04 not a model"), Err(GgufError::NotGguf));
        assert_eq!(parse(b""), Err(GgufError::NotGguf));
        let mut v1 = TINY.to_vec();
        v1[4] = 1;
        assert_eq!(parse(&v1), Err(GgufError::Version(1)));
        assert!(GgufError::Version(1).to_string().contains("not supported"));
        assert!(GgufError::NotGguf.to_string().contains("does not start with GGUF"));
        // A value type that does not exist.
        let mut bad = TINY.to_vec();
        let at = bad.windows(20).position(|w| w == b"general.architecture").unwrap() + 20;
        bad[at] = 99;
        assert!(matches!(parse(&bad), Err(GgufError::Bad(_))));
        // A key count far beyond the file is the truncation it is.
        let mut many = TINY.to_vec();
        many[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        let h = parse(&many).unwrap();
        assert!(h.partial || h.has_chat_template, "reads what is there, then stops");
    }

    #[test]
    fn the_split_keys_of_a_shard_are_read() {
        // `split.no` and `split.count` are u16 (llama.cpp gguf-split.cpp:243-245, plans/facts-ollama-store.md section 8).
        let mut b = TINY.to_vec();
        let count = u64::from_le_bytes(b[16..24].try_into().unwrap());
        b[16..24].copy_from_slice(&(count + 2).to_le_bytes());
        for (key, v) in [("split.no", 1u16), ("split.count", 2u16)] {
            b.extend((key.len() as u64).to_le_bytes());
            b.extend(key.as_bytes());
            b.extend(2u32.to_le_bytes());
            b.extend(v.to_le_bytes());
        }
        let h = parse(&b).unwrap();
        assert_eq!((h.split_no, h.split_count), (Some(1), Some(2)));
        assert_eq!((parse(TINY).unwrap().split_no, parse(TINY).unwrap().split_count), (None, None), "a single file has neither");
        assert!(serde_json::to_value(parse(TINY).unwrap()).unwrap().get("splitNo").is_none(), "the library's answer is unchanged for a single file");
    }

    #[test]
    fn quantisation_names() {
        assert_eq!((file_type_name(15).as_str(), file_type_name(7).as_str(), file_type_name(32).as_str(), file_type_name(999).as_str()), ("Q4_K_M", "Q8_0", "BF16", "type 999"));
    }

    #[test]
    fn a_file_on_disk_is_read_and_a_missing_one_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.gguf");
        std::fs::write(&p, TINY).unwrap();
        assert_eq!(read(&p).unwrap().architecture, "qwen3moe");
        assert!(read(&d.path().join("none.gguf")).is_err());
        std::fs::write(&p, b"hello").unwrap();
        assert_eq!(read(&p), Err(GgufError::NotGguf));
    }
}
