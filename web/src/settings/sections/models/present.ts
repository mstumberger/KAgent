// How a model is shown in the lists (models.md sections 7.4, 7.6 and 7.8): the label
// of its context window, its id as the owner reads it, why one cannot be used, and the
// options of a picker. A .ts file, so the component files export components only.
import type { ModelRow, ProviderView, Settings } from "../../../api";
import type { DropdownOption } from "../../Dropdown";
import { API_FORMATS } from "./shared";

/** What the detail of a provider asks of its section: run something on a provider, then load the lists again. */
export type Run = (label: string, fn: () => Promise<string | void>) => Promise<void>;

/** The message formats, in the order of the picker: OpenAI chat completions first. */
export const API_TYPE_ORDER = ["openai-chat-completions", "anthropic-messages", "openai-responses", "ollama-native", "gemini-generate-content"] as const;

export function apiFormatOptions(): DropdownOption[] {
  return API_TYPE_ORDER.map((type) => ({ value: type, label: API_FORMATS[type] ?? type }));
}

/** A decision model KAgent can ask (decision.md section 2): one a llama.cpp server listed. A list with an API of its own for it (OpenCode's) is not used. */
export const decides = (m: ModelRow): boolean => m.details?.kind === "decision" && !m.details.recommendedApi;

/** The tags shown in the skin's warning colour (chooser.md section 10). Every other tag is neutral. */
export const warnsTag = (tag: string): boolean => tag === "red-team" || tag === "uncensored";

/** A row that belongs in the group "Not used by KAgent": its provider's list says it is not a chat, an embedding or a decision model KAgent can use (models.md section 14.1). */
export const isNotUsed = (m: ModelRow): boolean => !!m.details && m.details.kind !== "chat" && m.details.kind !== "embedding" && !decides(m);

/** `$1.07 / $8.50`: USD per million tokens, input and output (below a cent: `<$0.01`). */
export function priceLabel(price: { input: number; output: number }): string {
  const one = (n: number) => (n > 0 && n < 0.01 ? "<$0.01" : `$${n.toFixed(2)}`);
  return `${one(price.input)} / ${one(price.output)}`;
}

/** `1M`, `128k`, `4096`. */
export function contextLabel(tokens: number): string {
  const round = (n: number) => String(Number(n.toFixed(1)));
  if (tokens >= 1_000_000) return `${round(tokens / 1_000_000)}M`;
  if (tokens >= 10_000) return `${round(tokens / 1_000)}k`;
  return String(tokens);
}

/** A model id as the owner reads it: Gemini's API answers `models/<id>`. */
export function bareId(id: string): string {
  return id.replace(/^models\//, "");
}

/** `models/x` and `x` are one model (models.md section 3). */
export function sameModel(a: string, b: string): boolean {
  return bareId(a) === bareId(b);
}

// The jobs a model id says it has (models.md section 3, first match wins): the table of `discovery.rs`.
const LIVE_IDS = ["-live", "native-audio", "realtime"];
const NO_JOB_IDS = ["embed", "tts", "transcribe", "audio", "whisper", "lyria", "imagen", "image", "banana", "veo", "robotics", "computer-use", "deep-research", "antigravity", "aqa"];

/** The roles a new row gets from its id. */
export function rolesFromId(id: string): string[] {
  const lower = id.toLowerCase();
  if (LIVE_IDS.some((k) => lower.includes(k))) return ["live"];
  if (NO_JOB_IDS.some((k) => lower.includes(k))) return [];
  return ["chat"];
}

const ROLE_KEYS = [
  ["chat", "chatModel"],
  ["fallback", "fallbackModel"],
  ["fast", "fastModel"],
  ["vision", "visionModel"],
  ["voice", "liveModel"],
  ["image", "imageModel"],
  ["decision", "decisionModel"],
] as const;

/** The jobs a model has in the settings, as the badges of its row. */
export function rolesInUse(ref: string, settings?: Settings): string[] {
  return ROLE_KEYS.filter(([, key]) => settings?.[key] === ref).map(([role]) => role);
}

/** Why a model cannot take a text job, or null when it can: what the daemon decides for `usable` (models.md section 2). */
/** Why a model cannot do a job, or null. `role` null checks only that it is there and switched on (video and music are judged by the list). */
export function unusableWhy(ref: string, providers: ProviderView[], role: string | null = "chat"): string | null {
  // A route is judged entry by entry on its card (routes.md section 9).
  if (ref.startsWith("route::")) return null;
  const [id, ...rest] = ref.split("::");
  const provider = providers.find((p) => p.id === id);
  const model = provider?.models.find((m) => m.id === rest.join("::"));
  if (!provider || !model) return "unknown model";
  if (!provider.enabled) return "provider switched off";
  if (!model.enabled) return "model switched off";
  // A decision model never chats, whatever roles are pinned on it (decision.md section 2).
  if (role !== null && (model.details?.kind === "decision" || !model.roles.includes(role))) return role === "chat" ? "not a chat model" : "does not make images";
  return null;
}
