//! The QR code of a pairing payload as a matrix the window draws (remote.md section 7.1): byte mode, error correction M, the smallest
//! version that holds the text. The matrix holds the pairing code: it goes into the one answer that holds the payload and nowhere else.

use qrcode::bits::Bits;
use qrcode::{Color, EcLevel, QrCode, Version};
use serde::Serialize;

/// `rows[y]` holds `size` characters, `1` a dark module and `0` a light one. The quiet zone is not part of it.
#[derive(Serialize, PartialEq, Eq)]
pub struct Matrix {
    pub size: usize,
    pub rows: Vec<String>,
}

/// `None` when no version holds the text.
pub fn matrix(payload: &str) -> Option<Matrix> {
    let code = (1..=40).find_map(|version| {
        let mut bits = Bits::new(Version::Normal(version));
        bits.push_byte_data(payload.as_bytes()).ok()?;
        bits.push_terminator(EcLevel::M).ok()?;
        QrCode::with_bits(bits, EcLevel::M).ok()
    })?;
    let size = code.width();
    let rows = code.to_colors().chunks(size).map(|row| row.iter().map(|c| if *c == Color::Dark { '1' } else { '0' }).collect()).collect();
    Some(Matrix { size, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: &str = r#"{"k":"kagent-pair"}"#;
    /// Printed once by this crate and read back with ZXing's decoder 3.5.2 (the app's library): the text of `KNOWN`, level M, no
    /// corrected error.
    const EXPECTED: [&str; 25] = [
        "1111111011001110101111111",
        "1000001000101100001000001",
        "1011101011100110101011101",
        "1011101001011110101011101",
        "1011101001111000001011101",
        "1000001010101010101000001",
        "1111111010101010101111111",
        "0000000000001010000000000",
        "1010001100010110100100101",
        "1111010010101101101100101",
        "0110101100011001001000001",
        "1101100010001100010100001",
        "1101001000011101101101011",
        "0000100000001001101100001",
        "1111011010001111100011011",
        "0000110111011010001000011",
        "1110111000000111111110010",
        "0000000010000111100010111",
        "1111111011010000101011001",
        "1000001000000101100010011",
        "1011101000011101111111011",
        "1011101000101001010010010",
        "1011101011001110000011011",
        "1000001001011010110111000",
        "1111111010000111111101001",
    ];

    #[test]
    fn a_known_text_has_a_known_matrix() {
        let got = matrix(KNOWN).unwrap();
        assert_eq!(got.size, EXPECTED.len(), "{:#?}", got.rows);
        assert_eq!(got.rows, EXPECTED);
    }

    #[test]
    fn the_version_grows_with_the_text_up_to_the_longest_payload() {
        // Byte mode at level M: version 1 holds 14 bytes, version 2 holds 26, version 17 holds 504 and version 18 holds 560.
        for (bytes, size) in [(14, 21), (15, 25), (26, 25), (504, 85), (505, 89), (512, 89)] {
            assert_eq!(matrix(&"a".repeat(bytes)).unwrap().size, size, "{bytes} bytes");
        }
        assert!(matrix(&"a".repeat(3000)).is_none());
    }
}
