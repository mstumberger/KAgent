//! What a file is by its first bytes (media.md sections 2 and 9.5): the audio types, a PDF, a video MP4. Nothing here parses a container
//! beyond its first 16 bytes.

/// A PDF by its first bytes (`%PDF-`), whatever the file is called.
pub fn is_pdf(b: &[u8]) -> bool {
    b.starts_with(b"%PDF-")
}

/// The audio type of a file by its first bytes: `(mime, extension)`; `None` when it is none of the six.
pub fn audio_type(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some(("audio/wav", "wav"))
    } else if b.len() >= 4 && (&b[0..3] == b"ID3" || (b[0] == 0xFF && b[1] & 0xE0 == 0xE0)) {
        Some(("audio/mpeg", "mp3"))
    } else if b.len() >= 4 && &b[0..4] == b"OggS" {
        Some(("audio/ogg", "ogg"))
    } else if b.len() >= 4 && b[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        Some(("audio/webm", "webm"))
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        // An upload keeps this reading (an uploaded MP4 is audio); a media job checks the brand with `is_video_mp4`.
        Some(("audio/mp4", "m4a"))
    } else if b.len() >= 4 && &b[0..4] == b"fLaC" {
        Some(("audio/flac", "flac"))
    } else {
        None
    }
}

/// The length of a WAV file in seconds, from its header; `None` for another format or a header that does not say.
pub fn wav_seconds(b: &[u8]) -> Option<f64> {
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut at, mut rate_bytes, mut data) = (12usize, 0u32, None);
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().ok()?) as usize;
        match &b[at..at + 4] {
            b"fmt " if at + 20 <= b.len() => rate_bytes = u32::from_le_bytes(b[at + 16..at + 20].try_into().ok()?),
            b"data" => {
                data = Some(size.min(b.len().saturating_sub(at + 8)));
                break;
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    (rate_bytes > 0).then(|| data.map(|d| d as f64 / f64::from(rate_bytes))).flatten()
}

/// The major brands of an MP4 or QuickTime video (review 1 of media jobs, S5): an allow list, so a picture in the same box format
/// (`heic`, `avif`, `mif1`), an audio MP4 or any brand not known here is not a video.
const VIDEO_BRANDS: [&[u8; 4]; 11] = [b"isom", b"iso2", b"iso3", b"iso4", b"iso5", b"iso6", b"mp41", b"mp42", b"avc1", b"M4V ", b"dash"];

/// An MP4 video by its first bytes: `....ftyp` and a major brand of `VIDEO_BRANDS` or QuickTime's `qt  `.
pub fn is_video_mp4(b: &[u8]) -> bool {
    b.len() >= 12 && &b[4..8] == b"ftyp" && (VIDEO_BRANDS.iter().any(|v| &b[8..12] == *v) || &b[8..12] == b"qt  ")
}

/// An audio MP4 by its first bytes: `....ftyp` and an audio brand (`M4A `, `M4B `, `M4P `).
pub fn is_audio_mp4(b: &[u8]) -> bool {
    b.len() >= 12 && &b[4..8] == b"ftyp" && matches!(&b[8..12], b"M4A " | b"M4B " | b"M4P ")
}
