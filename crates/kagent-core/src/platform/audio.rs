//! The audio programs a voice session in the daemon uses (docs/specs/voice-audio.md sections 2 and 3): which pair to run, their argument
//! lists, the device-name check and the parsers of `pactl`'s lists. Pure: nothing here starts a program or opens a device. The daemon's
//! `audio/` module runs what these build.

use std::path::{Path, PathBuf};

/// The microphone is read at this rate, mono, signed 16 bit little endian (what both engines take).
pub const CAPTURE_RATE: u32 = 16_000;
/// 40 ms of it: the frame the engines get.
pub const FRAME_SAMPLES: usize = 640;
/// The source and the sink the echo-cancel module makes for a session.
pub const AEC_SOURCE: &str = "kagent_aec_source";
pub const AEC_SINK: &str = "kagent_aec_sink";
/// What the desktop's microphone indicator shows (pw-cat's `-P` properties, SPA JSON).
const PROPS_CAPTURE: &str = "{ application.name=KAgent media.name=\"KAgent voice\" node.name=kagent_voice_capture }";
const PROPS_PLAY: &str = "{ application.name=KAgent media.name=\"KAgent voice\" node.name=kagent_voice_play }";
/// The tag of KAgent's own streams in the program's arguments: after a crash the leftovers are found by it (and by nothing else).
pub const TAG: &str = "node.name=kagent_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// `pw-record` and `pw-play`.
    PipeWire,
    /// `parec` and `pacat`, for a machine with PulseAudio only.
    Pulse,
}

/// The programs found for a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    pub backend: Backend,
    pub record: PathBuf,
    pub play: PathBuf,
    /// `pactl`, for the echo-cancel module; `None` means half duplex.
    pub pactl: Option<PathBuf>,
}

/// Look for the programs: in `only` when it is given (a test's folder, a debug build's seam: not checked), else on `PATH`, where a program is
/// accepted only when it is the system's (`trusted`): one that is not is refused with its path, not skipped.
pub fn find(only: Option<&Path>) -> Result<Programs, String> {
    find_by(|name: &str| -> Result<Option<PathBuf>, String> {
        match only {
            Some(dir) => Ok(Some(dir.join(name)).filter(|p| p.is_file())),
            None => match super::trusted::find(name) {
                super::trusted::Found::Missing => Ok(None),
                super::trusted::Found::Untrusted(why) => Err(why),
                super::trusted::Found::Trusted(p) => Ok(Some(p)),
            },
        }
    })
}

/// `find` over any lookup (`Err`: the program is there and not trusted; `Ok(None)`: missing).
pub fn find_by(get: impl Fn(&str) -> Result<Option<PathBuf>, String>) -> Result<Programs, String> {
    let pactl = get("pactl")?;
    if let Some(record) = get("pw-record")? {
        return match get("pw-play")? {
            Some(play) => Ok(Programs { backend: Backend::PipeWire, record, play, pactl }),
            None => Err(MISSING.into()),
        };
    }
    match (get("parec")?, get("pacat")?) {
        (Some(record), Some(play)) => Ok(Programs { backend: Backend::Pulse, record, play, pactl }),
        _ => Err(MISSING.into()),
    }
}

/// The refusal when the programs are not there: no silent fallback to the page.
pub const MISSING: &str = "Voice in KAgent needs pw-record and pw-play (the pipewire package; parec and pacat on a PulseAudio-only machine). They were not found, so the microphone stays off. Set Settings -> Voice -> Audio back to the window to use the browser's microphone.";

/// A device is a node name: letters, digits and `._:+@-`, at most 200 characters, not starting with `-` (so it is never an option of the
/// program) and with no space or quote (it is also put into the echo-cancel module's argument list). Empty is the default device.
pub fn check_device(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Ok(());
    }
    if name.chars().count() > 200 || name.starts_with('-') || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._:+@-".contains(c)) {
        return Err("a node name of at most 200 characters (letters, digits and ._:+@-), not starting with -".into());
    }
    Ok(())
}

/// The capture command's arguments (a target that is not a plain node name is refused here too: the name is checked where it is used). The last one is `-`: the samples go to standard output and no file is named.
fn capture_raw(backend: Backend, target: &str) -> Vec<String> {
    let mut a: Vec<String> = match backend {
        Backend::PipeWire => ["--raw", "--rate", "16000", "--channels", "1", "--format", "s16", "--latency", "20ms", "-P", PROPS_CAPTURE].map(String::from).to_vec(),
        Backend::Pulse => ["--raw", "--rate=16000", "--channels=1", "--format=s16le", "--latency-msec=20", "--property=application.name=KAgent", "--property=media.name=KAgent voice", "--property=node.name=kagent_voice_capture"].map(String::from).to_vec(),
    };
    match (backend, target) {
        (_, "") => {}
        (Backend::PipeWire, t) => a.extend(["--target".to_string(), t.to_string()]),
        (Backend::Pulse, t) => a.push(format!("--device={t}")),
    }
    if backend == Backend::PipeWire {
        a.push("-".into());
    }
    a
}

/// The playback command's arguments for audio at `rate`: it reads standard input.
fn play_raw(backend: Backend, rate: u32, target: &str) -> Vec<String> {
    let mut a: Vec<String> = match backend {
        Backend::PipeWire => ["--raw".to_string(), "--rate".into(), rate.to_string(), "--channels".into(), "1".into(), "--format".into(), "s16".into(), "-P".into(), PROPS_PLAY.into()].to_vec(),
        Backend::Pulse => vec!["--playback".into(), "--raw".into(), format!("--rate={rate}"), "--channels=1".into(), "--format=s16le".into(), "--property=application.name=KAgent".into(), "--property=media.name=KAgent voice".into(), "--property=node.name=kagent_voice_play".into()],
    };
    match (backend, target) {
        (_, "") => {}
        (Backend::PipeWire, t) => a.extend(["--target".to_string(), t.to_string()]),
        (Backend::Pulse, t) => a.push(format!("--device={t}")),
    }
    if backend == Backend::PipeWire {
        a.push("-".into());
    }
    a
}

/// `pactl` arguments that load the echo-cancel module for the session, with the owner's devices as its masters when they are named.
fn aec_raw(mic: &str, speaker: &str) -> Vec<String> {
    let mut a: Vec<String> = ["load-module", "module-echo-cancel", "aec_method=webrtc"].map(String::from).to_vec();
    a.push(format!("source_name={AEC_SOURCE}"));
    a.push(format!("sink_name={AEC_SINK}"));
    if !mic.is_empty() {
        a.push(format!("source_master={mic}"));
    }
    if !speaker.is_empty() {
        a.push(format!("sink_master={speaker}"));
    }
    a
}

/// `capture_raw` for a checked target: a name that is not a plain node name is refused, whoever calls.
pub fn capture_args(backend: Backend, target: &str) -> Result<Vec<String>, String> {
    check_device(target)?;
    Ok(capture_raw(backend, target))
}

/// `play_raw` for a checked target.
pub fn play_args(backend: Backend, rate: u32, target: &str) -> Result<Vec<String>, String> {
    check_device(target)?;
    Ok(play_raw(backend, rate, target))
}

/// `aec_raw` for checked devices (they become words of the module's argument list).
pub fn aec_load_args(mic: &str, speaker: &str) -> Result<Vec<String>, String> {
    check_device(mic)?;
    check_device(speaker)?;
    Ok(aec_raw(mic, speaker))
}

/// The index `pactl load-module` prints (one number on a line).
pub fn parse_module_index(out: &str) -> Option<u32> {
    out.lines().map(str::trim).find(|l| !l.is_empty()).and_then(|l| l.parse().ok())
}

/// From `pactl list short modules` (`index<TAB>name<TAB>arguments`): the modules an earlier session of KAgent left (their arguments name
/// `kagent_aec_`).
pub fn leftover_modules(list: &str) -> Vec<u32> {
    list.lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            let (index, name, args) = (c.next()?, c.next()?, c.next().unwrap_or(""));
            (name == "module-echo-cancel" && args.contains("kagent_aec_")).then(|| index.trim().parse().ok()).flatten()
        })
        .collect()
}

/// Whether `pactl list short sources` (or `sinks`) shows the node `name` (`index<TAB>name<TAB>...`).
pub fn lists_node(list: &str, name: &str) -> bool {
    list.lines().any(|l| l.split('\t').nth(1) == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_arguments_end_with_stdout_and_name_no_path() {
        let a = capture_args(Backend::PipeWire, "").unwrap();
        assert_eq!(a.join(" "), "--raw --rate 16000 --channels 1 --format s16 --latency 20ms -P { application.name=KAgent media.name=\"KAgent voice\" node.name=kagent_voice_capture } -");
        assert_eq!(a.last().unwrap(), "-");
        let t = capture_args(Backend::PipeWire, "kagent_aec_source").unwrap();
        assert_eq!(&t[t.len() - 3..], ["--target", "kagent_aec_source", "-"]);
        for b in [Backend::PipeWire, Backend::Pulse] {
            for args in [capture_args(b, "dev.x").unwrap(), play_args(b, 24_000, "dev.x").unwrap()] {
                assert!(args.iter().all(|x| !x.starts_with('/') && !x.contains(".wav") && !x.contains(".raw")), "no path: {args:?}");
            }
        }
    }

    #[test]
    fn the_play_arguments_carry_the_rate_and_the_target() {
        assert_eq!(play_args(Backend::PipeWire, 24_000, "").unwrap().join(" "), "--raw --rate 24000 --channels 1 --format s16 -P { application.name=KAgent media.name=\"KAgent voice\" node.name=kagent_voice_play } -");
        assert!(play_args(Backend::PipeWire, 16_000, "spk").unwrap().join(" ").ends_with("--target spk -"));
    }

    #[test]
    fn the_pulse_pair_has_its_own_arguments() {
        let c = capture_args(Backend::Pulse, "mic1").unwrap();
        assert!(c.contains(&"--rate=16000".to_string()) && c.contains(&"--device=mic1".to_string()) && !c.contains(&"-".to_string()), "{c:?}");
        let p = play_args(Backend::Pulse, 24_000, "").unwrap();
        assert_eq!(p[0], "--playback");
        assert!(p.contains(&"--rate=24000".to_string()));
    }

    #[test]
    fn the_argument_builders_refuse_a_bad_name_whoever_calls() {
        for bad in ["-o", "a b", "x;y"] {
            assert!(capture_args(Backend::PipeWire, bad).is_err() && play_args(Backend::Pulse, 16_000, bad).is_err(), "{bad}");
            assert!(aec_load_args(bad, "").is_err() && aec_load_args("", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_device_is_a_plain_node_name() {
        for ok in ["", "alsa_input.pci-0000_00_1f.3.analog-stereo", "bluez_input.AA_BB:CC.0", "kagent_aec_source"] {
            assert!(check_device(ok).is_ok(), "{ok}");
        }
        for bad in ["-o", "a b", "a\"b", "a\nb", "x;y", "a'b", &"a".repeat(201)] {
            assert!(check_device(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_echo_cancel_module_is_named_for_kagent_and_takes_the_owners_devices() {
        assert_eq!(aec_load_args("", "").unwrap().join(" "), "load-module module-echo-cancel aec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink");
        let a = aec_load_args("mic.1", "spk.2").unwrap();
        assert!(a.contains(&"source_master=mic.1".to_string()) && a.contains(&"sink_master=spk.2".to_string()));
    }

    #[test]
    fn pactl_output_is_read() {
        assert_eq!(parse_module_index("27\n"), Some(27));
        assert_eq!(parse_module_index("Failure: Module initialization failed\n"), None);
        let list = "3\tmodule-device-restore\t\n19\tmodule-echo-cancel\taec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink\n20\tmodule-echo-cancel\taec_method=webrtc source_name=mine\n";
        assert_eq!(leftover_modules(list), vec![19], "only the module with the KAgent names, never the owner's own echo-cancel");
        let sources = "1\talsa_input.x\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED\n2\tkagent_aec_source\tPipeWire\ts16le\tRUNNING\n";
        assert!(lists_node(sources, "kagent_aec_source") && !lists_node(sources, "kagent_aec_sink"));
    }

    #[test]
    fn a_program_that_is_not_trusted_is_refused_with_its_path_not_skipped() {
        let lookup = |name: &str| -> Result<Option<PathBuf>, String> {
            match name {
                "pw-record" => Err("/home/me/bin/pw-record is not trusted (it is not owned by root)".into()),
                _ => Ok(Some(PathBuf::from(format!("/usr/bin/{name}")))),
            }
        };
        let e = find_by(lookup).unwrap_err();
        assert!(e.contains("/home/me/bin/pw-record"), "{e}");
        let ok = find_by(|n: &str| Ok(Some(PathBuf::from(format!("/usr/bin/{n}"))))).unwrap();
        assert_eq!(ok.backend, Backend::PipeWire);
    }

    #[test]
    fn the_streams_carry_the_tag_the_leftover_scan_looks_for() {
        assert!(capture_args(Backend::PipeWire, "").unwrap().iter().any(|a| a.contains(TAG)));
        assert!(play_args(Backend::PipeWire, 24_000, "").unwrap().iter().any(|a| a.contains(TAG)));
        assert!(capture_args(Backend::Pulse, "").unwrap().iter().any(|a| a.contains(TAG)));
        assert!(play_args(Backend::Pulse, 24_000, "").unwrap().iter().any(|a| a.contains(TAG)));
    }

    #[test]
    fn the_programs_are_found_only_where_told_and_refused_plainly_when_missing() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(find(Some(d.path())).unwrap_err(), MISSING);
        crate::testkit::write_program(d.path().join("pw-record"), "#!/bin/sh\n");
        assert_eq!(find(Some(d.path())).unwrap_err(), MISSING, "pw-play is missing");
        crate::testkit::write_program(d.path().join("pw-play"), "#!/bin/sh\n");
        let p = find(Some(d.path())).unwrap();
        assert_eq!((p.backend, p.pactl), (Backend::PipeWire, None));
        crate::testkit::write_program(d.path().join("pactl"), "#!/bin/sh\n");
        assert!(find(Some(d.path())).unwrap().pactl.is_some());
        let e = tempfile::tempdir().unwrap();
        crate::testkit::write_program(e.path().join("parec"), "#!/bin/sh\n");
        crate::testkit::write_program(e.path().join("pacat"), "#!/bin/sh\n");
        assert_eq!(find(Some(e.path())).unwrap().backend, Backend::Pulse);
    }
}
