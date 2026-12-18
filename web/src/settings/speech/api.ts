// The routes of the voice providers (voice-providers.md section 6) and what they answer.
import { api } from "../../api";

export type SpeechKind = "stt" | "tts";

export interface VoiceProvider {
  id: string;
  name: string;
  /** The adapter: `openai`, `deepgram` or `elevenlabs`. */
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

export const speechApi = {
  get: () => api.get<VoiceProviders>("/api/voice/providers"),
  putKey: (id: string, key: string) => api.put<{ id: string; hasKey: boolean }>(`/api/voice/providers/${id}/key`, { key }),
  deleteKey: (id: string) => api.del<{ id: string; hasKey: boolean }>(`/api/voice/providers/${id}/key`),
  testStt: (audio: string, rate: number) => api.post<SttTest>("/api/voice/test/stt", { audio, rate }),
  testTts: () => api.post<TtsTest>("/api/voice/test/tts"),
};

/** The kind's models of a provider. */
export const modelsOf = (p: VoiceProvider, kind: SpeechKind): string[] => (kind === "stt" ? p.sttModels : p.ttsModels);
