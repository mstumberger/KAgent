# Spec: voice providers (V1, with V3 in voice.md and T2 in bots.md)

Status: v0.0.3, stage V1. Plan: `plans/voice-providers.md` (local, not committed). Terms: `GLOSSARY.md` (Live voice, Pipeline voice,
Voice provider). A **voice provider** does speech to text (`stt`) or text to speech (`tts`). The third kind of the plan, speech to
speech (`s2s`), is Gemini Live and stays as it is (`voice.md`).

## 1. What is built, and what is not

Built (V1): the provider layer for `stt` and `tts`, a catalog of three entries, the OpenAI-compatible adapter (OpenAI, Groq and "a
local server" are the same code with another address), keys in the keyring, the settings, the Speech card of Settings -> Voice with a
Test row each, the counters. V3 (pipeline voice, `voice.md` section 15) and T2 (Telegram voice notes, `bots.md` section 3.1) use it.

Not built: V2, local engines that KAgent downloads and runs (only "a local server at this address" exists: the owner starts it); V4,
more providers (Deepgram, ElevenLabs, Azure, AssemblyAI, Google, Cartesia) and a second live voice. A provider that streams audio in
(streaming speech to text) is not used: an utterance is sent whole.

## 2. The catalog (`kagent-providers/src/voice/catalog.json`)

Shipped inside the binary; read by `voice::catalog`. Order on the page: local first, then free, then paid. No price is kept: only the
pricing page.

| Field | Meaning |
|---|---|
| `id`, `name`, `kinds` | `local`, `groq`, `openai`; `stt` and/or `tts` |
| `free`, `freeNote`, `local` | the plan's columns; the note says where the claim comes from |
| `slovenian` | `yes`, `partly`, `no` or `unknown`. **All three are `unknown`**: the plan's claims came from comparison sites and none was checked against the provider's own page (the plan's rule: never guess). Whisper is known to list Slovenian; how well a provider does it is for the owner to hear |
| `pricingUrl`, `keyUrl` | the two links of the page; the local entry has no pricing page and links an example server |
| `base` | the fixed https address of the endpoints; none for the local entry, whose address the owner types |
| `keyOptional` | the provider works without a key (the local server) |
| `sttModels`, `ttsModels`, `voices` | the defaults offered; the first is used when the setting is empty |

The entries: `local` ("A local server (OpenAI-compatible)", stt and tts, free, key optional); `groq` (stt only here, base
`https://api.groq.com/openai/v1`, models `whisper-large-v3-turbo`, `whisper-large-v3`, "free tier with rate limits" from the plan, not
checked); `openai` (stt and tts, base `https://api.openai.com/v1`, paid). Every claim of the file is "from the plan, not verified" until
the owner checks it; the page shows the notes as they are.

## 3. The layer (`kagent-providers/src/voice/`)

```
mod.rs        Kind, SttRequest, Transcript, TtsRequest, SpeechAudio, AudioFormat, VoiceError, the traits SpeechToText and TextToSpeech
catalog.rs    the catalog above
openai.rs     OpenAiSpeech: /audio/transcriptions and /audio/speech at a base address, a key in a bearer header
multipart.rs  a multipart/form-data body by hand (no new dependency; Telegram's sendVoice uses it too)
wav.rs        PCM16 <-> WAV by hand
```

- `SpeechToText::transcribe(SttRequest{audio, mime, language hint, model, seconds}) -> Transcript{text, language, seconds,
  low_confidence}`. The request is `multipart/form-data` with `file`, `model`, `response_format`, `temperature 0` and `language` when
  a hint is given. `response_format` is `verbose_json` (language, duration and segments) except for the `gpt-4o*` models, which
  take only `json`: they give text and no language or confidence. A language is a code: `sl`, `en` or the provider's word lower-cased.
  `low_confidence` is Whisper's own rule: every segment has `no_speech_prob > 0.6` or `avg_logprob < -1.0`.
- `TextToSpeech::speak(TtsRequest{text, model, voice, format}) -> SpeechAudio{bytes, format, rate}`. JSON body `{model, input,
  voice, response_format}`. `AudioFormat::Pcm` asks for `pcm` (raw 16-bit mono, 24 kHz, the documented format); a server that answers
  400 or 422 for it is asked again for `wav` and the PCM is cut out of the WAV (its own rate is kept; stereo or 8-bit WAV is an error).
  `Opus` (an Ogg container) and `Mp3` are returned as they come. The text is sent whole per request: the caller splits the answer
  into sentence pieces, so the "stream" of the plan is the sequence of pieces, each a short request.
- Caps, checked before any request: audio at most 24 MB (`MAX_AUDIO_BYTES`) and 10 minutes (`MAX_AUDIO_SECS`); speech text at most
  1500 characters. Timeouts: 60 s for a transcription, 30 s for speech, 10 s to connect. No redirect is followed (a key in a header must
  not go to another host).
- Errors (`VoiceError`, `plain(provider)` is the sentence): no key, `401 403` wrong key, `402 429` quota ("the free quota or the balance
  is used up for now"), `413` or a cap too long, no answer unreachable, anything else "<provider> said: <status>: <the provider's message
  cut at 200 characters>". The daemon cuts the key out of such a message should the provider echo it. A 401 says nothing of the body.
- An address (`check_base`): http or https, a host, no user, password, query or fragment. **Loopback and private addresses are allowed
  here and only here**: the local entry. The hosted entries have their own fixed address and no setting changes it.

## 4. Settings (`voice`, config.md section 11)

| Key | Default | Meaning |
|---|---|---|
| `voice.engine` | `live` | `live` or `pipeline` (`voice.md` section 15). **Protected** |
| `voice.sttProvider` | `""` | a catalog id that does `stt`, or empty. **Protected** |
| `voice.sttModel` | `""` | empty: the first model of the catalog entry. Free |
| `voice.sttUrl` | `""` | the address of the local server; used only when the provider has no fixed base. **Protected** |
| `voice.ttsProvider`, `voice.ttsUrl` | `""` | the same for `tts`. **Protected** |
| `voice.ttsModel`, `voice.ttsVoice` | `""` | empty: the first of the entry. Free |

A provider that does not do the kind, or an address that `check_base` refuses, makes the patch fail with 400 (and the file invalid on
load). Protected keys are changed on the screen only: they decide where what is said goes (`voice-control.md` section 1; the key walk
`every_key_is_protected_or_free` makes each new key choose).

## 5. Keys

One key per provider, in the desktop keyring as `app=kagent, kind=voice, id=<provider>` (label "KAgent voice: <name>"), read into memory
at start. Without a keyring, or with `KAGENT_HOME` set (the rule of `secrets.rs`), a file `<config>/voice-<id>.secret` of 0600. A key
is one printable token of at most 512 characters. It is **never** in an API answer (only `hasKey`), a log line, an error or a test
output: `speech::tests` has a test for each. `PUT /api/voice/providers/:id/key {key}` and `DELETE` change it.

## 6. API (api.md section 3, the `/api/voice` rows)

| Route | Body | Answer |
|---|---|---|
| GET `/api/voice/providers` | | `{providers: [catalog entry + hasKey], stt: {provider, model, url, missing}, tts: {provider, model, voice, url, missing}, engine, usage}`; `missing` is the sentence of what is not set, or empty |
| PUT `/api/voice/providers/:id/key` | `{key}` | `{id, hasKey: true}`; 404 for an id outside the catalog, 400 for a key that is not one token |
| DELETE `/api/voice/providers/:id/key` | | `{id, hasKey: false}` |
| POST `/api/voice/test/stt` | `{audio: base64 PCM16 mono, rate?: 16000}` | `{text, language, seconds, lowConfidence, tookMs, provider, model}`; at most 15 s of audio; 400 when nothing is set (the sentence says where), 502 with the provider's plain sentence otherwise |
| POST `/api/voice/test/tts` | | `{audio: base64 PCM16, rate, sentence, tookMs, provider, model, voice}`: the fixed sentence "This is KAgent. Can you hear me?" |

A test costs one request and runs only from the owner's click on the page; nothing calls these routes by itself. The settings are
saved with `PUT /api/settings` as every setting is.

## 7. Counters (`usage.md` section 2)

Every answered request is one request of the provider `voice:<id>` and the model `stt:<model>` or `tts:<model>`, source `voice`, with
no tokens. A failed request is not counted. `GET /api/usage` has `speech: [{id, name, today, month, models}]`; the Speech card shows
"N requests today". These providers are not in the model providers' list: they have no limits and no tightest-limit bar.

## 8. The page: Settings -> Voice, card "Speech" (`web/src/settings/sections/Speech.tsx`)

- A line of privacy at the top: "With a hosted provider, what you say goes to that provider. A local server keeps it on your
  machine or your network." and, for Gemini Live, nothing changes.
- Two blocks, "Speech to text" and "Text to speech". Each lists the providers of the catalog that do the kind, local and free first,
  as a radio row: name, "Free" or "Paid", "Local", the Slovenian column ("Slovenian: unknown"), the note, and two links (pricing page,
  where to get a key). A "none" row clears the choice.
- The picked provider opens its form: the key field (a password input; "Key stored" with Remove once there is one; never shown), the
  address field for the local entry (with the hint "http://127.0.0.1:8000/v1"), the model (the themed dropdown with the catalog models;
  a text input for the local entry, whose models are the server's own) and, for text to speech, the voice.
- The **Test** row of each block: speech to text records 3 seconds from the microphone (a 3-2-1 countdown, the level meter) and shows
  the transcript, the language and the time; text to speech plays the fixed sentence and shows the time to the audio. An error is
  shown as the provider's plain sentence. A Test never runs by itself and the button says it makes one request.
- The engine switch (`voice.engine`, "Live voice" or "Pipeline voice") is in this card with the honest line of the plan: pipeline
  voice is slower than live (about 1 to 3 s to the first sound with a fast Brain), what is mis-heard comes from the speech-to-text
  provider chosen, and it works offline with local parts and a local Brain. A change applies to the next session.
- Usage line per picked provider: "N requests today, M this month".

## 9. Tests (no network, no key of any provider)

- `kagent-providers::voice`: multipart, WAV, the catalog, the answer parsing (fixtures **from documentation, not recorded**: OpenAI's
  `verbose_json` with the duration as a string, the `json` of the gpt-4o models, a silent clip), the caps before any request, the
  address rules, the key never in `Debug` or an error.
- `kagentd::speech` with a fake OpenAI-compatible server on loopback (`speech/fake.rs`): the multipart request and its bearer header;
  nothing set says where to set it; a missing key is named; a wrong provider or address is refused by the settings; every status
  becomes the plain sentence naming the provider; a server that is down; a server with no raw PCM is asked for WAV; every answered
  request is counted as `stt` or `tts` and a failed one is not; the key is in no answer of the API and cut out of a provider's message.
- `settings_tool`: the provider, the address and the engine are protected; the model and voice are free.
- Web (`scripts/test-speech-web.py`, headless Chrome with a fake microphone; the routes of the card are mocked from the real `catalog.json`): the
  card in each state, the key never shown, a Test of each kind, a failing Test, the engine switch and the Voice view of the pipeline (its engine
  line, its details, an ignored utterance, a notice, a session that cannot start).
- `scripts/test-pipeline.py`: the whole pipeline in a test daemon against a fake speech server and a fake chat model (`voice.md` section 15.6).
- Not verified without the owner: a real provider's answer (the fixtures are from documentation), a real microphone and speaker,
  Slovenian quality.
