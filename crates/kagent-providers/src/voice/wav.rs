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
    pcm16(wav).ok().flatten().map(|p| (p.pcm, p.rate))
}

/// A 16-bit mono PCM WAV: its samples, and the sample rate and the byte rate read from the SAME `fmt ` chunk.
#[derive(Debug, PartialEq, Eq)]
pub struct Pcm16 {
    pub pcm: Vec<u8>,
    pub rate: u32,
    pub byte_rate: u32,
}

/// One parser for a WAV (security review 2 of local speech, N1): `Ok(None)` when it is not a WAV or not 16-bit mono PCM; `Err` for a
/// WAV with more than one `fmt ` chunk before its data (its fields could then come from two chunks); else the samples with the sample
/// rate and the byte rate of its one `fmt ` chunk.
pub fn pcm16(wav: &[u8]) -> Result<Option<Pcm16>, &'static str> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Ok(None);
    }
    let mut at = 12;
    let mut fmt: Option<Option<(u32, u32)>> = None;
    while at + 8 <= wav.len() {
        let id = &wav[at..at + 4];
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().map_err(|_| "the WAV is cut")?) as usize;
        let body = at + 8;
        if id == b"fmt " {
            if fmt.is_some() {
                return Err("the WAV has more than one format chunk");
            }
            let le16 = |o: usize| wav.get(body + o..body + o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
            let le32 = |o: usize| wav.get(body + o..body + o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            fmt = Some(match (le16(0), le16(2), le32(4), le32(8), le16(14)) {
                (Some(1), Some(1), Some(rate), Some(byte_rate), Some(16)) => Some((rate, byte_rate)),
                _ => None,
            });
        } else if id == b"data" {
            let Some(Some((rate, byte_rate))) = fmt else { return Ok(None) };
            let mut end = body.saturating_add(size).min(wav.len());
            if (end - body) % 2 == 1 {
                end -= 1;
            }
            return Ok(Some(Pcm16 { pcm: wav[body..end].to_vec(), rate, byte_rate }));
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    Ok(None)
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
        assert_eq!(pcm16(&wav).unwrap().unwrap().byte_rate, 32_000);
        assert_eq!(pcm16(b"OggS"), Ok(None));
        // Two fmt chunks: the second could carry the rate and the first the byte rate; refused (N1).
        let mut two = wav[..36].to_vec();
        two.extend_from_slice(&wav[12..36]);
        two.extend_from_slice(&wav[36..]);
        assert!(pcm16(&two).is_err(), "two format chunks");
        assert_eq!(to_pcm16(&two), None);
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
