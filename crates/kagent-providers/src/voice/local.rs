//! The local speech engines behind the two traits (local-speech.md sections 6 and 7): whisper.cpp (`whisper-cli`) for speech to text,
//! Piper (`python3 -m piper_tts`) for text to speech. One run per request in the sandbox of `kagent_core::sandbox::speech`: the audio or
//! the text in a 0600 file of the run's own folder, a fixed argument list KAgent builds (the model and the voice from the catalog's fixed
//! lists, the paths KAgent's own), the transcript from standard output, the speech from the WAV it wrote. Nothing here downloads anything.

use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::sandbox::speech::{run, SpeechFail, SpeechJob, WorkDir};
use kagent_core::sandbox::Cached;

use super::adapter::{bare_mime, check_audio, MAX_AUDIO_ANSWER};
use super::{language_code, wav, AudioFormat, SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError, MAX_SPEECH_CHARS};

pub const WHISPER_TIMEOUT: Duration = Duration::from_secs(300);
pub const PIPER_TIMEOUT: Duration = Duration::from_secs(60);
/// What a run may print, and the largest file it may write.
pub const STDOUT_CAP: usize = 1024 * 1024;
pub const FILE_CAP: u64 = 64 * 1024 * 1024;
const MEMORY_MB: u32 = 6144;
const TASKS_MAX: u32 = 256;
/// Linux `O_NOFOLLOW` and `O_NONBLOCK`.
const O_NOFOLLOW: i32 = 0o400000;
const O_NONBLOCK: i32 = 0o4000;
/// One local speech run at a time in this process (security review 1, SHOULD 7): a second request waits its turn.
static RUNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
/// Said to a request that waited its whole time limit for another run to end.
pub const BUSY: &str = "local speech is busy with another run and this one waited its whole time limit; try again in a moment";

/// The threads a run uses: whisper is told this number (`-t`, facts A.6), and the cpu-seconds limit counts them.
pub fn run_threads() -> u32 {
    all_cores().clamp(1, 8)
}

/// The machine's cores, at least 1: Piper is told no thread count and may use them all, so its CPU limit counts them all (N3).
pub fn all_cores() -> u32 {
    std::thread::available_parallelism().map_or(4, |n| n.get() as u32).max(1)
}

/// What every run of an engine needs: the checked program, the folders shown to it, where its work folders go, the proven sandbox.
#[derive(Clone)]
pub struct LocalRun {
    pub program: PathBuf,
    /// The program's folders and the model's folder, read-only at their own paths.
    pub read_only: Vec<PathBuf>,
    /// Where each run makes its own folder (0700, removed after).
    pub work_root: PathBuf,
    pub sandbox: Arc<Cached>,
    /// Credential files and folders inside `read_only`, hidden from the program (`grants::masks`).
    pub masks: Vec<(PathBuf, bool)>,
}

impl std::fmt::Debug for LocalRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalRun").field("program", &self.program).field("read_only", &self.read_only).finish_non_exhaustive()
    }
}

impl LocalRun {
    /// `threads`: the threads the program may run, which the CPU limit counts (whisper's `-t`, all cores for Piper).
    async fn go(&self, args: Vec<String>, work: &WorkDir, timeout: Duration, threads: u32) -> Result<Vec<u8>, VoiceError> {
        let _turn = match tokio::time::timeout(timeout, RUNS.acquire()).await {
            Ok(Ok(permit)) => permit,
            _ => return Err(VoiceError::Other(BUSY.into())),
        };
        let probe = self.sandbox.get().await;
        let job = SpeechJob {
            program: self.program.clone(),
            args,
            read_only: self.read_only.clone(),
            work: work.path.clone(),
            timeout,
            stdout_cap: STDOUT_CAP,
            file_cap: FILE_CAP,
            memory_mb: MEMORY_MB,
            tasks_max: TASKS_MAX,
            threads,
            masks: self.masks.clone(),
        };
        run(&probe, &job).await.map_err(|f| match f {
            SpeechFail::TimedOut(_) | SpeechFail::TooMuchOutput(_) => VoiceError::TooLong(f.plain()),
            other => VoiceError::Other(other.plain()),
        })
    }

    fn work(&self) -> Result<WorkDir, VoiceError> {
        WorkDir::new(&self.work_root).map_err(|e| VoiceError::Other(format!("the run's folder could not be made ({e})")))
    }
}

fn arg(p: &std::path::Path) -> String {
    p.display().to_string()
}

/// whisper.cpp: `<whisper-cli> -m <model> -l <sl|en|auto> -t <threads> -f <in> -np -nt -ng` (facts A.6).
#[derive(Debug, Clone)]
pub struct LocalWhisper {
    pub run: LocalRun,
    /// The model file, `ggml-<model>.bin`.
    pub model: PathBuf,
}

/// The file ending whisper.cpp is given for an audio type, or `None` for a type it does not take.
pub fn whisper_ending(mime: &str) -> Option<&'static str> {
    match bare_mime(mime).as_str() {
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/ogg" | "audio/opus" | "application/ogg" => Some("ogg"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        _ => None,
    }
}

/// The rates a WAV may claim (local-speech.md section 6): below and above, the header is refused before anything is read into memory.
pub const MIN_WAV_RATE: u32 = 8_000;
pub const MAX_WAV_RATE: u32 = 192_000;

/// A 16-bit mono WAV at another rate as 16 kHz (the documented safe form, facts A.7); any other file as it is. The header is checked
/// first (security work: a WAV comes from a file the owner or a chat sent): its sample rate within `MIN_WAV_RATE..=MAX_WAV_RATE`, its
/// byte rate equal to two bytes per sample (a header whose two fields disagree is refused), its length counted from that same rate
/// against `MAX_AUDIO_SECS`, and the resampled audio at most twice `MAX_AUDIO_BYTES`.
pub fn to_16k(audio: &[u8]) -> Result<Vec<u8>, VoiceError> {
    use super::{MAX_AUDIO_BYTES, MAX_AUDIO_SECS};
    let parsed = wav::pcm16(audio).map_err(|why| VoiceError::Other(format!("{why}; it is not taken")))?;
    let Some(wav::Pcm16 { pcm, rate, byte_rate }) = parsed else { return Ok(audio.to_vec()) };
    if !(MIN_WAV_RATE..=MAX_WAV_RATE).contains(&rate) {
        return Err(VoiceError::Other(format!("the WAV says {rate} samples a second; KAgent takes {MIN_WAV_RATE} to {MAX_WAV_RATE}")));
    }
    if u64::from(byte_rate) != u64::from(rate) * 2 {
        return Err(VoiceError::Other("the WAV's header disagrees with itself (its byte rate is not two bytes per sample)".into()));
    }
    let seconds = pcm.len() as f64 / 2.0 / f64::from(rate);
    if seconds > MAX_AUDIO_SECS {
        return Err(VoiceError::TooLong(format!("over {} minutes", MAX_AUDIO_SECS as u32 / 60)));
    }
    if rate == 16_000 {
        return Ok(audio.to_vec());
    }
    let samples: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    let n = (samples.len() as u64 * 16_000 / u64::from(rate)) as usize;
    if n.saturating_mul(2) > MAX_AUDIO_BYTES * 2 {
        return Err(VoiceError::TooLong("the audio would be too large at 16 kHz".into()));
    }
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let at = i as f64 * f64::from(rate) / 16_000.0;
        let (j, frac) = (at.floor() as usize, at.fract());
        let a = f64::from(samples.get(j).copied().unwrap_or(0));
        let b = f64::from(samples.get(j + 1).copied().unwrap_or(samples.get(j).copied().unwrap_or(0)));
        out.extend_from_slice(&((a + (b - a) * frac).round() as i16).to_le_bytes());
    }
    Ok(wav::from_pcm16(&out, 16_000))
}

/// The language argument: the caller's hint when it is Slovenian or English, else detection.
pub fn whisper_language(hint: Option<&str>) -> &'static str {
    match hint.map(language_code).as_deref() {
        Some("sl") => "sl",
        Some("en") => "en",
        _ => "auto",
    }
}

impl LocalWhisper {
    /// The threads of a run: its `-t`, and what its CPU limit counts.
    pub fn threads() -> u32 {
        run_threads()
    }

    /// The fixed argument list of one run.
    pub fn args(&self, language: &str, input: &std::path::Path) -> Vec<String> {
        ["-m".into(), arg(&self.model), "-l".into(), language.into(), "-t".into(), Self::threads().to_string(), "-f".into(), arg(input), "-np".into(), "-nt".into(), "-ng".into()].to_vec()
    }
}

#[async_trait]
impl SpeechToText for LocalWhisper {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError> {
        check_audio(&request)?;
        let ending = whisper_ending(&request.mime).ok_or_else(|| VoiceError::Other(format!("whisper.cpp takes WAV, Ogg, MP3 or FLAC, not {}", bare_mime(&request.mime))))?;
        let audio = if ending == "wav" { to_16k(&request.audio)? } else { request.audio };
        let work = self.run.work()?;
        let input = work.put(&format!("in.{ending}"), &audio).map_err(|e| VoiceError::Other(format!("the audio could not be written ({e})")))?;
        let language = whisper_language(request.language.as_deref());
        let out = self.run.go(self.args(language, &input), &work, WHISPER_TIMEOUT, LocalWhisper::threads()).await?;
        let text = String::from_utf8_lossy(&out).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        Ok(Transcript { text, language: (language != "auto").then(|| language.to_string()), seconds: request.seconds, low_confidence: false })
    }
}

/// Piper: `<python3> -m piper_tts -m <voice> --data-dir <voice folder> -f <out.wav> --input-file <in.txt>` (facts B.22 to B.24).
#[derive(Debug, Clone)]
pub struct LocalPiper {
    pub run: LocalRun,
    /// The voice of the fixed list that is set and installed.
    pub voice: String,
    /// Its folder (`<data>/speech/piper/<voice>/`).
    pub voice_dir: PathBuf,
}

impl LocalPiper {
    /// Piper is told no thread count: its CPU limit counts every core of the machine, not the 8 of whisper (security review 2, N3).
    pub fn threads() -> u32 {
        all_cores()
    }

    pub fn args(&self, out: &std::path::Path, input: &std::path::Path) -> Vec<String> {
        ["-m".into(), "piper_tts".into(), "-m".into(), self.voice.clone(), "--data-dir".into(), arg(&self.voice_dir), "-f".into(), arg(out), "--input-file".into(), arg(input)].to_vec()
    }
}

#[async_trait]
impl TextToSpeech for LocalPiper {
    /// Piper makes WAV only: the answer is PCM whatever format was asked, and `format` says so.
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError> {
        let text = request.text.trim();
        if text.is_empty() {
            return Err(VoiceError::Other("there is no text".into()));
        }
        if text.chars().count() > MAX_SPEECH_CHARS {
            return Err(VoiceError::TooLong(format!("{} characters is over the {MAX_SPEECH_CHARS} limit", text.chars().count())));
        }
        // A voice asked for by a caller is never an argument: it must be the one set (and installed), else it is refused.
        let asked = request.voice.trim();
        if !asked.is_empty() && asked != self.voice {
            return Err(VoiceError::Other(format!("only the voice set in Settings -> Voice is installed for Piper here ({})", self.voice)));
        }
        let work = self.run.work()?;
        let input = work.put("in.txt", text.as_bytes()).map_err(|e| VoiceError::Other(format!("the text could not be written ({e})")))?;
        let out = work.path.join("out.wav");
        self.run.go(self.args(&out, &input), &work, PIPER_TIMEOUT, LocalPiper::threads()).await?;
        piper_answer(&read_plain_file(&out, MAX_AUDIO_ANSWER)?)
    }
}

/// Piper's WAV as PCM: 16-bit mono, at a rate within `MIN_WAV_RATE..=MAX_WAV_RATE` (security review 2, N2), else refused.
fn piper_answer(bytes: &[u8]) -> Result<SpeechAudio, VoiceError> {
    let (pcm, rate) = wav::to_pcm16(bytes).ok_or_else(|| VoiceError::Other("Piper's answer is not a 16-bit mono WAV".into()))?;
    if !(MIN_WAV_RATE..=MAX_WAV_RATE).contains(&rate) {
        return Err(VoiceError::Other(format!("Piper's WAV says {rate} samples a second; KAgent takes {MIN_WAV_RATE} to {MAX_WAV_RATE}")));
    }
    Ok(SpeechAudio { bytes: pcm, format: AudioFormat::Pcm, rate })
}

/// A regular file the program wrote, at most `cap` bytes: looked at without following a link first (a FIFO, a device or a link is
/// refused before it is opened), then opened with `O_NOFOLLOW | O_NONBLOCK` (a file swapped for a FIFO in between does not block).
fn read_plain_file(path: &std::path::Path, cap: usize) -> Result<Vec<u8>, VoiceError> {
    use std::io::Read;
    let first = std::fs::symlink_metadata(path).map_err(|_| VoiceError::Other("the program wrote no audio".into()))?;
    if !first.file_type().is_file() {
        return Err(VoiceError::Other("the program's answer is not a plain file".into()));
    }
    let f = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path).map_err(|_| VoiceError::Other("the program wrote no audio".into()))?;
    let meta = f.metadata().map_err(|e| VoiceError::Other(e.to_string()))?;
    if !meta.is_file() {
        return Err(VoiceError::Other("the program's answer is not a plain file".into()));
    }
    if meta.len() > cap as u64 {
        return Err(VoiceError::Other("the answer is too large".into()));
    }
    let mut bytes = Vec::new();
    f.take(cap as u64 + 1).read_to_end(&mut bytes).map_err(|e| VoiceError::Other(e.to_string()))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runner() -> LocalRun {
        LocalRun { program: "/opt/w/bin/whisper-cli".into(), read_only: vec!["/opt/w".into()], work_root: "/d/speech/run".into(), sandbox: Arc::new(Cached::new()), masks: Vec::new() }
    }

    #[test]
    fn the_argument_lists_are_fixed_and_carry_no_caller_text() {
        let w = LocalWhisper { run: runner(), model: "/d/speech/whisper/ggml-base.bin".into() };
        let n = run_threads().to_string();
        assert_eq!(w.args("sl", std::path::Path::new("/d/run/in.wav")), ["-m", "/d/speech/whisper/ggml-base.bin", "-l", "sl", "-t", n.as_str(), "-f", "/d/run/in.wav", "-np", "-nt", "-ng"]);
        assert!((1..=8).contains(&run_threads()));
        for (hint, lang) in [(Some("Slovenian"), "sl"), (Some("en-US"), "en"), (Some("de"), "auto"), (Some("; rm -rf /"), "auto"), (None, "auto")] {
            assert_eq!(whisper_language(hint), lang, "{hint:?}");
        }
        let p = LocalPiper { run: runner(), voice: "sl_SI-artur-medium".into(), voice_dir: "/d/speech/piper/sl_SI-artur-medium".into() };
        let a = p.args(std::path::Path::new("/d/run/out.wav"), std::path::Path::new("/d/run/in.txt"));
        assert_eq!(a, ["-m", "piper_tts", "-m", "sl_SI-artur-medium", "--data-dir", "/d/speech/piper/sl_SI-artur-medium", "-f", "/d/run/out.wav", "--input-file", "/d/run/in.txt"]);
    }

    #[test]
    fn whisper_takes_four_types_and_a_wav_goes_to_16_khz() {
        assert_eq!(whisper_ending("audio/ogg; codecs=opus"), Some("ogg"));
        assert_eq!(whisper_ending("audio/wav"), Some("wav"));
        assert_eq!(whisper_ending("audio/webm"), None);
        assert_eq!(whisper_ending("audio/mp4"), None);
        let pcm48: Vec<u8> = (0..4800i16).flat_map(|i| (i % 100).to_le_bytes()).collect();
        let (pcm, rate) = wav::to_pcm16(&to_16k(&wav::from_pcm16(&pcm48, 48_000)).unwrap()).unwrap();
        assert_eq!((rate, pcm.len() / 2), (16_000, 1600));
        let ogg = b"OggS-not-a-wav".to_vec();
        assert_eq!(to_16k(&ogg).unwrap(), ogg, "anything else goes as it is");
        let w16 = wav::from_pcm16(&pcm48, 16_000);
        assert_eq!(to_16k(&w16).unwrap(), w16);
    }

    /// MUST 1 of the first security review: a header's rate is what sizes the resampled audio, so a crafted one must not reach it.
    #[tokio::test]
    async fn a_wav_whose_header_asks_for_more_than_its_audio_is_refused_before_any_run() {
        let w = LocalWhisper { run: runner(), model: "/nonexistent".into() };
        let pcm: Vec<u8> = vec![0; 200];
        let ask = |audio: Vec<u8>| SttRequest { audio, mime: "audio/wav".into(), language: None, model: "base".into(), seconds: None };
        // Rate 1: the old code made 16 000 samples of every one (24 MB of data asked for about 400 GB).
        let e = w.transcribe(ask(wav::from_pcm16(&pcm, 1))).await.unwrap_err();
        assert!(e.plain("x").contains("1 samples a second"), "{e:?}");
        assert!(w.transcribe(ask(wav::from_pcm16(&pcm, 400_000))).await.unwrap_err().plain("x").contains("samples a second"));
        // A byte rate of 0 (the field the length check of an artifact reads) with a real sample rate: the two disagree.
        let mut zero = wav::from_pcm16(&pcm, 48_000);
        zero[28..32].copy_from_slice(&0u32.to_le_bytes());
        assert!(w.transcribe(ask(zero)).await.unwrap_err().plain("x").contains("disagrees"));
        // Longer than ten minutes by its own sample rate, whatever the caller said.
        let long = wav::from_pcm16(&vec![0; 8_000 * 2 * 601], 8_000);
        assert!(matches!(w.transcribe(ask(long)).await.unwrap_err(), VoiceError::TooLong(_)));
        assert!(!std::path::Path::new("/d/speech/run").exists(), "nothing was run");
    }

    /// Security review 2, N2 and N3: Piper's own WAV rate is bounded; Piper's CPU limit counts all cores.
    #[test]
    fn pipers_answer_rate_is_bounded_and_its_cpu_limit_counts_every_core() {
        let pcm = vec![0u8; 64];
        assert_eq!(piper_answer(&wav::from_pcm16(&pcm, 22_050)).unwrap().rate, 22_050);
        for rate in [1, 7_999, 192_001, u32::MAX / 2] {
            let e = piper_answer(&wav::from_pcm16(&pcm, rate)).unwrap_err();
            assert!(e.plain("x").contains("samples a second"), "{rate}: {e:?}");
        }
        assert_eq!(LocalPiper::threads(), std::thread::available_parallelism().map_or(4, |n| n.get() as u32));
        assert_eq!(LocalWhisper::threads(), run_threads());
    }

    /// SHOULD 8: a FIFO (or a link) where the WAV should be is refused at once, never opened for a blocking read.
    #[test]
    fn an_answer_that_is_not_a_regular_file_is_refused_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("out.wav");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        let p = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read_plain_file(&p, 1024).map_err(|e| e.plain("x")));
        });
        let got = rx.recv_timeout(Duration::from_secs(3)).expect("reading a FIFO blocked");
        assert!(got.unwrap_err().contains("not a plain file"));
        let link = dir.path().join("link.wav");
        std::os::unix::fs::symlink("/etc/hostname", &link).unwrap();
        assert!(read_plain_file(&link, 1024).unwrap_err().plain("x").contains("not a plain file"));
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(&fifo) {
            let _ = std::io::Write::write_all(&mut f, b"x");
        }
    }

    /// SHOULD 7: one run at a time; a request that cannot get its turn within its time limit is told so.
    #[tokio::test]
    async fn a_second_run_waits_and_gives_up_busy_at_its_time_limit() {
        let held = RUNS.acquire().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut r = runner();
        r.work_root = dir.path().join("run");
        let work = r.work().unwrap();
        let e = r.go(vec![], &work, Duration::from_millis(200), 1).await.unwrap_err();
        assert!(e.plain("x").contains(BUSY), "{e:?}");
        drop(held);
    }

    #[tokio::test]
    async fn a_type_whisper_does_not_take_and_text_over_the_cap_are_refused_before_any_run() {
        let w = LocalWhisper { run: runner(), model: "/nonexistent".into() };
        let e = w.transcribe(SttRequest { audio: vec![1, 2], mime: "audio/webm".into(), language: None, model: "base".into(), seconds: None }).await.unwrap_err();
        assert!(e.plain("x").contains("takes WAV, Ogg, MP3 or FLAC"), "{e:?}");
        let p = LocalPiper { run: runner(), voice: "sl_SI-artur-medium".into(), voice_dir: "/nonexistent".into() };
        let long = TtsRequest { text: "a".repeat(MAX_SPEECH_CHARS + 1), model: "piper".into(), voice: String::new(), format: AudioFormat::Pcm };
        assert!(matches!(p.speak(long).await.unwrap_err(), VoiceError::TooLong(_)));
        let other = TtsRequest { text: "hello".into(), model: "piper".into(), voice: "../../etc/passwd".into(), format: AudioFormat::Mp3 };
        assert!(p.speak(other).await.unwrap_err().plain("x").contains("only the voice set"));
        assert!(!std::path::Path::new("/d/speech/run").exists(), "nothing was made");
    }
}
