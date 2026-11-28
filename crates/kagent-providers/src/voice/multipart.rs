//! A multipart/form-data body written by hand: `reqwest`'s own multipart feature would add a crate, and the speech endpoints and
//! Telegram's `sendVoice` need only text fields and one file.

/// A form being built.
pub struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Default for Multipart {
    fn default() -> Self {
        Self { boundary: format!("kagent{}", uuid::Uuid::new_v4().simple()), body: Vec::new() }
    }
}

/// A header value must not carry a quote or a line break.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '"' | '\r' | '\n' | '\\')).collect()
}

impl Multipart {
    pub fn text(mut self, name: &str, value: &str) -> Self {
        self.body.extend_from_slice(format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n", self.boundary, clean(name)).as_bytes());
        self
    }

    pub fn file(mut self, name: &str, filename: &str, mime: &str, bytes: &[u8]) -> Self {
        self.body.extend_from_slice(
            format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", self.boundary, clean(name), clean(filename), clean(mime)).as_bytes(),
        );
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
        self
    }

    /// The `Content-Type` header and the body.
    pub fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        (format!("multipart/form-data; boundary={}", self.boundary), self.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_has_its_fields_its_file_and_a_closing_boundary() {
        let (content_type, body) = Multipart::default().text("model", "whisper-1").file("file", "a\"b.wav", "audio/wav", &[1, 2, 3]).finish();
        let boundary = content_type.strip_prefix("multipart/form-data; boundary=").unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.starts_with(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n")));
        assert!(text.contains("name=\"file\"; filename=\"ab.wav\"\r\nContent-Type: audio/wav\r\n\r\n"), "a quote in a name is dropped: {text}");
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        assert!(body.windows(5).any(|w| w == [0x0d, 0x0a, 1, 2, 3].as_slice() || w == [b'\n', 1, 2, 3, b'\r']), "the file bytes are in the body");
    }
}
