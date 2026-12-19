//! WAV in and out for 16-bit mono PCM, by hand: the page sends raw PCM16, a speech-to-text endpoint wants a file, and a text-to-speech
//! server that cannot answer raw PCM answers WAV.

/// `pcm` (16-bit little endian mono) as a WAV file.
pub fn from_pcm16(pcm: &[u8], rate: u32) -> Vec<u8> {
    let len = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// The PCM16 mono samples (as bytes) and the rate of a WAV file; `None` when it is not 16-bit mono PCM. A data chunk that claims more than the
/// file has (a streamed WAV with an unknown length) is read to the end.
pub fn to_pcm16(wav: &[u8]) -> Option<(Vec<u8>, u32)> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut rate = None;
    while at + 8 <= wav.len() {
        let id = &wav[at..at + 4];
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        if id == b"fmt " && body + 16 <= wav.len() {
            let format = u16::from_le_bytes(wav[body..body + 2].try_into().ok()?);
            let channels = u16::from_le_bytes(wav[body + 2..body + 4].try_into().ok()?);
            let bits = u16::from_le_bytes(wav[body + 14..body + 16].try_into().ok()?);
            if format != 1 || channels != 1 || bits != 16 {
                return None;
            }
            rate = Some(u32::from_le_bytes(wav[body + 4..body + 8].try_into().ok()?));
        } else if id == b"data" {
            let mut end = body.saturating_add(size).min(wav.len());
            if (end - body) % 2 == 1 {
                end -= 1;
            }
            return Some((wav[body..end].to_vec(), rate?));
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    None
}

/// The byte rate of a WAV's `fmt ` chunk (bytes per second, offset 8 of the chunk), whatever its format; `None` when there is none.
pub fn byte_rate(wav: &[u8]) -> Option<u32> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    while at + 8 <= wav.len() {
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        if &wav[at..at + 4] == b"fmt " {
            return wav.get(body + 8..body + 12).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_survives_a_trip_through_a_wav_file() {
        let pcm: Vec<u8> = (0..200u16).flat_map(|i| (i * 100).to_le_bytes()).collect();
        let wav = from_pcm16(&pcm, 16_000);
        assert_eq!(wav.len(), 44 + pcm.len());
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(to_pcm16(&wav), Some((pcm, 16_000)));
        assert_eq!(byte_rate(&wav), Some(32_000));
        assert_eq!(byte_rate(b"OggS"), None);
    }

    #[test]
    fn what_is_not_16_bit_mono_wav_is_not_read() {
        assert_eq!(to_pcm16(b"OggS"), None);
        assert_eq!(to_pcm16(&[]), None);
        let mut stereo = from_pcm16(&[0, 0, 0, 0], 24_000);
        stereo[22] = 2;
        assert_eq!(to_pcm16(&stereo), None, "stereo");
        let mut open = from_pcm16(&[1, 0, 2, 0], 24_000);
        open[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(to_pcm16(&open), Some((vec![1, 0, 2, 0], 24_000)), "a streamed file with no length is read to its end");
    }
}
