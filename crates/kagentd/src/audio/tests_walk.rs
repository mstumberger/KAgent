//! Who may open the microphone (voice-audio.md section 4): the walk over the daemon's sources, and the settings that decide where the
//! audio is.

use std::path::{Path, PathBuf};

/// The files that make an `OwnerStart`: its own module, the API route, the tray and listen on start.
const MAY_MAKE: [&str; 4] = ["audio/session.rs", "audio/http.rs", "tray.rs", "listen_start/start.rs"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The lines of `text` that make an `OwnerStart`, outside its test code.
fn makers(text: &str) -> usize {
    let code = text.split("#[cfg(test)]").next().unwrap_or("");
    code.lines().filter(|l| !l.trim_start().starts_with("//") && l.contains(&["OwnerStart", "::new("].concat())).count()
}

#[test]
fn only_the_owners_three_gestures_make_an_owner_start() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    let mut found = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let name = rel.rsplit('/').next().unwrap_or("");
        if name.starts_with("tests") || name.ends_with("_tests.rs") {
            continue;
        }
        let n = makers(&std::fs::read_to_string(&f).unwrap());
        if n > 0 {
            found.push((rel, n));
        }
    }
    for (rel, n) in &found {
        assert!(MAY_MAKE.contains(&rel.as_str()), "{rel} makes an OwnerStart ({n}x): only {MAY_MAKE:?} may (voice-audio.md section 4, rule 1)");
    }
    assert!(found.iter().any(|(r, _)| r == "audio/http.rs"), "the API route is one of them: {found:?}");
    // The definition: one constructor, crate-private, in the session module.
    let session = std::fs::read_to_string(src.join("audio/session.rs")).unwrap();
    assert!(session.contains("pub struct OwnerStart(());") && session.contains("pub(crate) fn new() -> Self"), "a private field, one constructor");
}

#[test]
fn the_audio_settings_are_protected_keys_a_model_cannot_set() {
    for key in ["voice.audio", "voice.micDevice", "voice.speakerDevice", "voice.echoCancel"] {
        assert!(crate::settings_tool::keys::is_protected(key), "{key}");
    }
}

#[test]
fn the_audio_settings_have_their_defaults_and_their_checks() {
    use crate::sections::{VoiceAudio, VoiceSection};
    let mut s = crate::settings::Settings::defaults();
    let d = s.voice_config();
    assert_eq!((d.audio, d.mic_device.as_str(), d.speaker_device.as_str(), d.echo_cancel), (VoiceAudio::Page, "", "", true), "the window until the owner has checked real hardware");
    s.patch(json!({"voice": {"audio": "daemon", "micDevice": "alsa_input.pci-0000_00_1f.3.analog-stereo", "echoCancel": false}})).unwrap();
    let v: VoiceSection = s.voice_config();
    assert_eq!((v.audio, v.echo_cancel), (VoiceAudio::Daemon, false));
    assert!(s.patch(json!({"voice": {"micDevice": "-o bad"}})).is_err(), "a name that is an option of the program");
    assert!(s.patch(json!({"voice": {"speakerDevice": "a b"}})).is_err());
    assert!(s.patch(json!({"voice": {"audio": "cloud"}})).is_err());
    assert_eq!(s.voice_config().mic_device, "alsa_input.pci-0000_00_1f.3.analog-stereo", "a rejected patch leaves the value");
}

use serde_json::json;
