# Spec: voice providers (V1, with V3 in voice.md and T2 in bots.md)

Status: v0.0.3, stage V1. Plan: `plans/voice-providers.md` (local, not committed). Terms: `GLOSSARY.md` (Live voice, Pipeline voice,
Voice provider). A **voice provider** does speech to text (`stt`) or text to speech (`tts`). The third kind of the plan, speech to
speech (`s2s`), is Gemini Live and stays as it is (`voice.md`).

## 1. What is built, and what is not

Built (V1): the provider layer for `stt` and `tts`, a catalog of three entries, the OpenAI-compatible adapter (OpenAI, Groq and "a
local server" are the same code with another address), keys in the keyring, the settings, the Speech card of Settings -> Voice -> Speech with a
Test row each, the counters. V3 (pipeline voice, `voice.md` section 15) and T2 (Telegram voice notes, `bots.md` section 3.1) use it.

Built (V4, part 1, A-v4): Deepgram and ElevenLabs, each for speech to text and text to speech, batch requests (section 10).

Built (V2): local engines, whisper.cpp for speech to text and Piper for text to speech, as programs the owner installs and KAgent
runs in the sandbox; KAgent downloads only their model and voice files, on the owner's click, licence first (`local-speech.md`).

Not built: the
rest of V4: more providers (Azure, AssemblyAI, Google, Cartesia) and a second live voice; the streaming and WebSocket variants of
Deepgram and ElevenLabs. A provider that streams audio in
(streaming speech to text) is not used: an utterance is sent whole.

## 2. The catalog (`kagent-providers/src/voice/catalog.json`)

Shipped inside the binary; read by `voice::catalog`. Order on the page: local first, then free, then paid. No price is kept: only the
pricing page.

| Field | Meaning |
|---|---|
| `id`, `name`, `kinds` | `local`, `groq`, `openai`, `deepgram`, `elevenlabs`; `stt` and/or `tts` |
| `api` | which adapter speaks to it: `openai` (the default when absent), `deepgram`, `elevenlabs` |
| `free`, `freeNote`, `local` | the plan's columns; the note says where the claim comes from |
| `slovenian` | `yes`, `partly`, `no` or `unknown`. **All three are `unknown`**: the plan's claims came from comparison sites and none was checked against the provider's own page (the plan's rule: never guess). Whisper is known to list Slovenian; how well a provider does it is for the owner to hear |
| `pricingUrl`, `keyUrl` | the two links of the page; the local entry has no pricing page and links an example server |
| `base` | the fixed https address of the endpoints; none for the local entry, whose address the owner types |
| `keyOptional` | the provider works without a key (the local server) |
| `sttModels`, `ttsModels`, `voices` | the defaults offered; the first is used when the setting is empty |
| `voiceTyped` | the voice is an id the owner types (no list is shipped, none is guessed); text to speech is not set until it is typed. Default false |

The entries: `local` ("A local server (OpenAI-compatible)", stt and tts, free, key optional); `groq` (stt only here, base
`https://api.groq.com/openai/v1`, models `whisper-large-v3-turbo`, `whisper-large-v3`, "free tier with rate limits" from the plan, not
checked); `openai` (stt and tts, base `https://api.openai.com/v1`, paid); `deepgram` and `elevenlabs` (stt and tts, paid, section 10). Every claim of the file is "from the plan, not verified" until
the owner checks it; the page shows the notes as they are.

## 3. The layer (`kagent-providers/src/voice/`)

```
mod.rs        Kind, SttRequest, Transcript, TtsRequest, SpeechAudio, AudioFormat, VoiceError, the traits SpeechToText and TextToSpeech
catalog.rs    the catalog above
openai.rs     OpenAiSpeech: /audio/transcriptions and /audio/speech at a base address, a key in a bearer header
deepgram.rs   DeepgramSpeech: /v1/listen and /v1/speak, `Authorization: Token <key>` (section 10.1, 10.2)
elevenlabs.rs ElevenLabsSpeech: /v1/text-to-speech/{voice_id} and /v1/speech-to-text, `xi-api-key` (section 10.3, 10.4)
adapter.rs    Adapter: the one of the three a catalog entry's `api` names; shared sending, the reason of a transport error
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
  cut at 200 characters>". The key is cut out of the body and of the message found in it BEFORE anything is cut short (`said(body,
  key)`, `hide_key`), and the daemon cuts out again the whole key and a leading part of it of 8 or more characters left at the end of a
  message. A 401 says nothing of the body. An answer is read a piece at a time: audio up to 32 MB, a transcript or an error body up to
  1 MB; past that the reading stops and the error is "the answer is too large".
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
| `voice.ttsModel`, `voice.ttsVoice` | `""` | empty: the first of the entry. Free. For ElevenLabs the voice is a voice id (section 10.3): checked on the patch |
| `voice.elevenlabsRegion` | `""` | the host of ElevenLabs, for both kinds: `""` is `api.elevenlabs.io`; `us`, `eu`, `in`, `sg` are the documented regional hosts (section 10.3). Nothing else. **Protected** |

A provider that does not do the kind, or an address that `check_base` refuses, makes the patch fail with 400 (and the file invalid on
load). Protected keys are changed on the screen only: they decide where what is said goes (`voice-control.md` section 1; the key walk
`every_key_is_protected_or_free` makes each new key choose).

## 5. Keys

One key per provider (`local`, `groq`, `openai`, `deepgram`, `elevenlabs`), in the desktop keyring as `app=kagent, kind=voice, id=<provider>` (label "KAgent voice: <name>"), read into memory
at start. Without a keyring, or with `KAGENT_HOME` set (the rule of `secrets.rs`), a file `<config>/voice-<id>.secret` of 0600. A key
is one printable token of at most 512 characters. It is **never** in an API answer (only `hasKey`), a log line, an error or a test
output: `speech::tests` has a test for each. `PUT /api/voice/providers/:id/key {key}` and `DELETE` change it.

## 6. API (api.md section 3, the `/api/voice` rows)

| Route | Body | Answer |
|---|---|---|
| GET `/api/voice/providers` | | `{providers: [catalog entry + hasKey], stt: {provider, model, url, missing}, tts: {provider, model, voice, url, missing}, engine, usage, elevenlabs: {region, regions: [{id, host}]}}`; `missing` is the sentence of what is not set, or empty; `regions` are the documented hosts of section 10.3 |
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

## 8. The page: Settings -> Voice -> Speech, card "Speech" (`web/src/settings/sections/Speech.tsx`)

- A line of privacy at the top: "With a hosted provider, what you say goes to that provider. A local server keeps it on your
  machine or your network." and, for Gemini Live, nothing changes.
- Two blocks, "Speech to text" and "Text to speech". Each lists the providers of the catalog that do the kind, local and free first,
  as a radio row: name, "Free" or "Paid", "Local", the Slovenian column ("Slovenian: unknown"), the note, and two links (pricing page,
  where to get a key). A "none" row clears the choice.
- The picked provider opens its form: the key field (a password input; "Key stored" with Remove once there is one; never shown), the
  address field for the local entry (with the hint "http://127.0.0.1:8000/v1"), the model (the themed dropdown with the catalog models;
  a text input for the local entry, whose models are the server's own) and, for text to speech, the voice: the themed dropdown of the
  entry's voices, a text input for the local entry and for an entry with `voiceTyped` (ElevenLabs: "the voice id from your ElevenLabs
  voice library"), and no voice row for an entry with neither (Deepgram: "the voice is part of the model"). ElevenLabs has a Region row
  (the five hosts of section 10.3, the default first). Picking another provider than the last one picked on the page clears the model and, for
  text to speech, the voice: the last provider's names mean nothing to the next (an OpenAI voice is no ElevenLabs id). Coming back to
  the same provider through "None" keeps them.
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
- Deepgram and ElevenLabs (section 10.5).
- Not verified without the owner: a real provider's answer (the fixtures are from documentation), a real microphone and speaker,
  Slovenian quality.

## 10. Deepgram and ElevenLabs (V4, part 1)

The wire format is from the providers' documentation read on 2026-12-15 (`plans/facts-speech-deepgram-elevenlabs.md`, local). What
the pages do not say is not guessed: an error the pages do not describe is handled by its HTTP status alone (section 3's sentences),
and every such point is listed in 10.6. Batch requests only: no `callback`, no webhook, no streaming. Every request goes to the
documented host over https, the shared client follows no redirect, and the key is only in its header.

### 10.1 Deepgram speech to text

- `POST https://api.deepgram.com/v1/listen`, header `Authorization: Token <key>`, the audio bytes as the body with `Content-Type` the
  audio's own type (`audio/wav`, `audio/ogg`, `audio/mpeg`...; parameters cut off).
- Query: `model` (default `nova-3`; the list `nova-3`, `nova-2`, `enhanced`, `base`), `smart_format=true`, and `language=<hint>` when
  the caller knows the language, else `detect_language=true`.
- The text is `results.channels[0].alternatives[0].transcript` (trimmed; an empty transcript is an answer with no text). The language
  is the hint when one was given, else unknown (the page does not name where the detected language is); no duration, no confidence.
  A 200 without that path is "the answer has no transcript".
- The caps of section 3 hold. A request that runs over 10 minutes is answered `504`: "Deepgram stops a request that runs over 10
  minutes (504): send a shorter recording" (a `TooLong`).

### 10.2 Deepgram text to speech

- `POST https://api.deepgram.com/v1/speak`, the same header, JSON `{"text": ...}`.
- Query: `model`: the voice is part of the model (default `aura-2-thalia-en`; the list `aura-2-thalia-en`, `aura-asteria-en`). The
  setting `voice.ttsVoice` and a tool's `voice` are not used for Deepgram. The format, only the combinations the page lists:
  `Pcm` is `encoding=linear16&container=wav&sample_rate=24000` (the WAV's header gives the rate; a body without one is taken as raw
  16-bit mono at 24 kHz); `Opus` is `encoding=opus&container=ogg&sample_rate=48000` (Telegram's voice note); `Mp3` is
  `encoding=mp3&bit_rate=48000`.
- The page gives no character limit per request: the cap is section 3's 1500 characters (`DeepgramSpeech::with_max_chars` changes it;
  nothing sets another value). The callers already split long text into sentences.

### 10.3 ElevenLabs text to speech

- `POST https://<host>/v1/text-to-speech/<voice_id>`, header `xi-api-key: <key>`, JSON `{"text", "model_id"}`. The host is
  `api.elevenlabs.io`, or by `voice.elevenlabsRegion`: `us` `api.us.elevenlabs.io`, `eu` `api.eu.residency.elevenlabs.io`, `in`
  `api.in.residency.elevenlabs.io`, `sg` `api.sg.residency.elevenlabs.io`. No other host can be set.
- `voice_id` is a path segment: 1 to 64 characters of ASCII letters, digits, `_` and `-`, checked on the settings patch and again
  before the request (a tool's `voice` too). Anything else (a `/`, a `.`, a space, `%`) is refused; no free text reaches the URL. KAgent
  ships no voice list (the page names "Get voices" without its shape): the owner types the id, and text to speech is not set until he
  does ("ElevenLabs needs a voice id: type it in Settings -> Voice -> Speech.").
- `model_id`: default `eleven_multilingual_v2`; the list `eleven_multilingual_v2`, `eleven_flash_v2_5`, `eleven_flash_v2`, `eleven_v3`,
  `eleven_v4`. The characters per request by model are the page's table (`eleven_v4` 100000, `eleven_v3` 5000, `eleven_flash_v2_5`
  40000, `eleven_flash_v2` 30000, `eleven_multilingual_v2` and `_v1` 10000; a model not in it: 5000, the smallest); the cap is the
  smaller of that and section 3's 1500, refused before the request.
- `output_format` (query): `Pcm` is `wav_24000` (under 44.1 kHz, so no tier note applies; the header gives the rate); `Mp3` is
  `mp3_44100_128`, the default every tier has. `Opus`: the page does not say the container, and Telegram needs Ogg, so it is refused
  before any request ("ElevenLabs does not say its Opus comes in Ogg: MP3 is used"); the Telegram voice note then asks for MP3 (bots.md
  section 3.1 already does that on any error).
- A `422` carries `detail: [{loc, msg, type}]`: the first `msg` is shown, cut as in section 3.
- `create_audio` asks again as PCM after a `400` or `422` only for the OpenAI-compatible adapter (a server that has no MP3); for
  Deepgram and ElevenLabs such an answer is a refused request and is not sent again. A `voice` given to `create_audio` for a provider
  with no voice list and no typed voice (Deepgram) is answered "not done": the voice is part of the model.

### 10.4 ElevenLabs speech to text (Scribe)

- `POST https://<host>/v1/speech-to-text` (the host of 10.3), header `xi-api-key`, `multipart/form-data` with `model_id` (default
  `scribe_v3`; the list `scribe_v3`, `scribe_v2`; never the deprecated `scribe_v1`), `file` (the audio, its type and an
  `audio.<ext>` name) and `language_code` when the caller knows the language.
- The text is `text` (trimmed), the language `language_code`; no duration, no confidence. A 200 without `text` is "the answer has
  no text". A clip known to be under 100 ms is refused before the request (the page's minimum).

### 10.5 Errors, keys, spend, tests

- Statuses: section 3's mapping (`401 403` wrong key, `402 429` quota, `413` too long, Deepgram's `504` above, anything else "<status>:
  <message>"). The message of a body is read from `error.message`, `error`, `detail` (a string, or the first `msg` of a list),
  `err_msg` or `message` (Deepgram's two documented error shapes), else the body as text; always cut at 200 characters, one line, and
  the daemon cuts the key out. A 401 says nothing of the body. The transcript stays untrusted text for whatever reads it.
- Keys: slots `voice/deepgram` ("KAgent voice: Deepgram") and `voice/elevenlabs` ("KAgent voice: ElevenLabs"), files
  `voice-deepgram.secret`, `voice-elevenlabs.secret`; section 5's rules.
- Spend: no price is shipped (the pages read give none). A request is counted (section 7) and costs "price unknown" unless the owner
  enters a price in `settings.media.speechPrices` (`stt:deepgram`, `tts:elevenlabs`...; media.md section 8.1), which works for these
  entries as for the others.
- Tests (no network, no key): `kagent-providers::voice::{deepgram, elevenlabs}`: the answer parsing (fixtures from documentation, not
  recorded; missing fields; an empty transcript), the query of each format, the voice-id and region rules, the character limits, the
  `504` and `422` messages. `kagentd::speech` against the fake server with the base of the entry replaced (test only): the request of
  each of the four calls (method, path, query, the auth header in its exact form, the body), each status, the key in no message, the
  settings (`elevenlabsRegion`, the voice id), the counters. Web: `scripts/test-speech-web.py` lists the five providers and checks the
  Deepgram and ElevenLabs forms.

### 10.6 Not verified (the pages do not say, or nothing real was asked)

No real request to Deepgram or ElevenLabs was made; every fixture is from documentation. Not stated by the pages: Deepgram's error body
for a bad key, its rate limits, its TTS characters per request (1500 is KAgent's cap), the content type of its TTS answer, where the
detected language is; whether `wav_24000` and `bit_rate=48000` for MP3 are accepted exactly as written (they are inside the listed
ranges); Deepgram MP3 relies on the default `container` and `sample_rate` (neither is sent); the format of `language_code` that
ElevenLabs speech to text expects (the facts give ISO 639-1 only for text to speech; the caller's hint is sent as it is); ElevenLabs' bodies for 401, 429 and a used-up quota (the errors page was not readable), its concurrency per plan, the
container of its Opus; the voice ids; prices; which languages each model takes (Slovenian stays `unknown`); the links of the card
(the "Get a key" links are the documentation pages read; no pricing link is shipped, the pages read name none).
