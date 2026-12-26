// The routes of the voice providers (voice-providers.md section 6) and what they answer.
import { api } from "../../api";

export type SpeechKind = "stt" | "tts";

export interface VoiceProvider {
  id: string;
  name: string;
  /** The adapter: `openai`, `deepgram` or `elevenlabs`; a local engine KAgent runs: `whisper` or `piper` (local-speech.md). */
  api: string;
  kinds: SpeechKind[];
  free: boolean;
  freeNote: string;
  local: boolean;
  /** `yes`, `partly`, `no` or `unknown`. */
  slovenian: string;
  pricingUrl: string;
  keyUrl: string;
  base: string | null;
  keyOptional: boolean;
  sttModels: string[];
  ttsModels: string[];
  voices: string[];
  /** The voice is an id the owner types (ElevenLabs): no list is shipped. */
  voiceTyped?: boolean;
  note: string;
  hasKey: boolean;
}

export interface SpeechPick {
  provider: string;
  model: string;
  url: string;
  voice?: string;
  /** The sentence of what is not set, or empty. */
  missing: string;
}

export interface SpeechUsage {
  id: string;
  name: string;
  today: number;
  month: number;
}

export interface VoiceProviders {
  providers: VoiceProvider[];
  stt: SpeechPick;
  tts: SpeechPick;
  engine: "live" | "pipeline";
  usage: SpeechUsage[];
  /** The documented hosts of ElevenLabs and the one set (`voice.elevenlabsRegion`, empty is the default host). */
  elevenlabs?: { region: string; regions: { id: string; host: string }[] };
}

export interface SttTest {
  text: string;
  language: string | null;
  seconds: number;
  lowConfidence: boolean;
  tookMs: number;
  provider: string;
  model: string;
}

export interface TtsTest {
  audio: string;
  rate: number;
  sentence: string;
  tookMs: number;
  provider: string;
  model: string;
  voice: string;
}

/** A licence as KAgent states it (local-speech.md section 3): its name, KAgent's line, the link. */
export interface Licence {
  name: string;
  summary: string;
  url: string;
}

export interface LocalFile {
  name: string;
  url: string;
  host: string;
  /** The size the project's page shows. */
  documented: string;
  maxBytes: number;
  /** The published SHA-256, or null: none is published. */
  sha256: string | null;
  /** The SHA-256 recorded at the first download, if there was one. */
  known: string | null;
  /** A plain file KAgent did not record is at this path and nothing is pinned or recorded: Install replaces it. */
  replaces: boolean;
}

export interface LocalChoice {
  id: string;
  licence: Licence;
  files: LocalFile[];
  installed: boolean;
  /** A fingerprint is recorded for a file of this choice: the card offers to forget it, also when nothing is installed. */
  fingerprint: boolean;
  state: "installed" | "downloading" | "failed" | "notInstalled";
  progress: number | null;
  error: string | null;
  /** A file of it the Move would bring from the old folder (models-folder.md section 13): shown in place of Install. */
  inOldFolder?: string | null;
}

export interface LocalEngine {
  id: "whisper" | "piper";
  provider: string;
  name: string;
  program: { what: string; path: string; install: string; ok: boolean; why: string };
  projectUrl: string;
  licence: Licence;
  choices: LocalChoice[];
}

/** `GET /api/voice/local` (local-speech.md section 8). */
export interface LocalView {
  engines: LocalEngine[];
  checksumNote: string;
  sandbox: { ok: boolean; why: string };
}

export const speechApi = {
  local: () => api.get<LocalView>("/api/voice/local"),
  install: (engine: string, choice: string, licenceAccepted: boolean) => api.post<LocalView>(`/api/voice/local/${engine}/install`, { choice, licenceAccepted }),
  remove: (engine: string, choice: string, forgetFingerprint: boolean) =>
    api.del<LocalView & { freedBytes: number }>(`/api/voice/local/${engine}/${encodeURIComponent(choice)}${forgetFingerprint ? "?forgetFingerprint=true" : ""}`),
  get: () => api.get<VoiceProviders>("/api/voice/providers"),
  putKey: (id: string, key: string) => api.put<{ id: string; hasKey: boolean }>(`/api/voice/providers/${id}/key`, { key }),
  deleteKey: (id: string) => api.del<{ id: string; hasKey: boolean }>(`/api/voice/providers/${id}/key`),
  testStt: (audio: string, rate: number) => api.post<SttTest>("/api/voice/test/stt", { audio, rate }),
  testTts: () => api.post<TtsTest>("/api/voice/test/tts"),
};

/** The kind's models of a provider. */
export const modelsOf = (p: VoiceProvider, kind: SpeechKind): string[] => (kind === "stt" ? p.sttModels : p.ttsModels);

/** A local engine KAgent runs (local-speech.md): no key, no address, a fixed list. */
export const isEngine = (p: VoiceProvider): boolean => p.api === "whisper" || p.api === "piper";
