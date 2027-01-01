// The model, provider and capability types of the API (api.md section 2), moved from api.ts.
/** What the built-in rules give a model, and what is sent with a request: the config of config.md section 3, resolved (models.md section 4). */
export interface ResolvedModelConfig {
  enabled: boolean;
  contextWindow: number;
  maxOutputTokens: number;
  supportsToolCall: boolean;
  supportsImage: boolean;
  reasoningLevels: string[];
  /** A level and the body patch sent for it. */
  reasoningPatches: Record<string, unknown>;
  supportsLive: boolean;
  /** The model answers to a JSON schema as `response_format` (models.md section 4). */
  supportsJsonSchema?: boolean;
  liveProtocol: string | null;
  requestPatch: unknown;
  roles: string[];
}

/** The personal patch of a model: what the owner changed. The dialog edits these six fields (models.md section 1). */
export interface ModelConfigPatch {
  contextWindow?: number;
  maxOutputTokens?: number;
  supportsToolCall?: boolean;
  supportsImage?: boolean;
  supportsJsonSchema?: boolean;
  reasoningLevels?: string[];
  reasoningPatches?: Record<string, unknown>;
}

/** What a provider's own list says about a model (models.md section 14). Prices are USD per million tokens. */
export interface ModelDetails {
  /** `chat`, `embedding`, or another type of the list (`decision`, `image`, `video`, `realtime`, `transcription`, `other`). */
  kind: string;
  recommendedApi?: string;
  inputPrice?: number;
  outputPrice?: number;
  free: boolean;
  /** USD per image, when the provider's list says (media.md section 8.1). */
  imagePrice?: number | null;
  /** A free model that answers only inside its vendor's own client, until a test with the owner's key answered. */
  gated: boolean;
  freeAnswered?: boolean | null;
}

/** One row of a provider in `GET /api/providers`. `inherited` is what the rules give it, `effective` what is sent. */
export interface ModelRow {
  id: string;
  name: string;
  enabled: boolean;
  /** `chat`, `live`, or empty: no job. */
  roles: string[];
  /** On: `config` holds only the overrides. Off: its six fields are the model's settings. */
  smart: boolean;
  /** The model's own API format; null: the provider's (models.md section 11). */
  apiType?: string | null;
  effectiveApiType?: string;
  details?: ModelDetails | null;
  /** The tags that are shown (models.md section 14.0), never acted on; then where they come from. Absent from an older daemon. */
  tags?: string[];
  listedTags?: string[];
  autoTags?: string[];
  ownTags?: string[];
  hiddenTags?: string[];
  /** Free only inside OpenCode, and not yet answered: cannot be picked. */
  locked?: boolean;
  config: ModelConfigPatch;
  inherited: ResolvedModelConfig;
  effective: ResolvedModelConfig;
  /** What the owner set about what the model takes and makes (media.md section 1). */
  capabilities?: CapabilitiesPatch;
  /** In force: the owner's, else the provider's list, else the id's rules, else text to text. */
  effectiveCapabilities?: Capabilities;
  /** The same with nothing the owner set. */
  inheritedCapabilities?: Capabilities;
  /** Where the kinds came from: `owner`, `list` or `rules`. */
  capabilitiesFrom?: { input: string; output: string };
  /** The price of its tokens in use (spend.md section 1); absent from a daemon of before. */
  tokenPrice?: PriceInUse;
}

/** A kind of content (media.md section 1). */
export type Medium = "text" | "image" | "audio" | "video";
export const MEDIA: Medium[] = ["text", "image", "audio", "video"];
export interface Capabilities {
  input: Medium[];
  output: Medium[];
  tools: boolean;
  reasoning: boolean;
}
/** What a call of an image model costs, as the owner typed it (media.md section 8.1): `amount` is decimal text. */
export interface MediaPrice {
  unit: "image" | "megapixel" | "second" | "kchars" | "request";
  amount: string;
  currency: string;
}
/** What a chat model's tokens cost (spend.md section 1): decimal text per million tokens; the cache parts may be left out. */
export interface TokenPrice {
  inputPerMTok: string;
  outputPerMTok: string;
  cacheReadPerMTok?: string;
  cacheWritePerMTok?: string;
  currency: string;
}
/** The price in use on a model row: the owner's, the provider's list or the template's; a local model; or null: no price. */
export type PriceInUse = { price: TokenPrice; source: "owner" | "list" | "template" } | { local: true } | null;
export type CapabilitiesPatch = Partial<Capabilities> & { price?: MediaPrice; tokenPrice?: TokenPrice };

/** What `POST /api/providers` sends: a template with its key, or `custom` with a name, an address and a format. */
export interface NewProvider {
  templateId: string;
  apiKey?: string;
  name?: string;
  baseUrl?: string;
  apiType?: string;
  /** `own`: a llama.cpp router on the owner's own machine, so it counts as local (local-models.md section 13.8). */
  machine?: "own";
}

export interface ProviderView {
  id: string;
  name: string;
  templateId: string;
  enabled: boolean;
  /** The provider is on this machine or network: the daemon decides (chooser.md section 2). */
  local?: boolean;
  /** The tightest limit of the provider, or null (usage.md section 5). */
  tightestLimit?: import("./usage").Limit | null;
  api: { type: string; baseUrl: string; headers: Record<string, string> };
  apiKeyMasked: string;
  hasKey: boolean;
  /** The named keys of the provider: names only, never a key (routes.md section 4). */
  credentials?: { name: string; hasKey: boolean }[];
  models: ModelRow[];
  modelsFetchedAt?: string | null;
  lastError: string;
}

/** One model of a list of `GET /api/models` (`chat`, `fast`, `live`, `vision`): enabled, with the role of its list. */
export interface ModelView {
  id: string;
  name: string;
  /** `<providerId>::<modelId>`. */
  ref: string;
  config: ResolvedModelConfig;
  /** The kinds it makes and takes (media.md section 1); absent from an older daemon. */
  makes?: Medium[];
  accepts?: Medium[];
  /** USD per image, when the provider's list says. */
  imagePrice?: number | null;
  /** The model's tags (models.md section 14.0): shown, never acted on. */
  tags?: string[];
}

export interface Template {
  id: string;
  name: string;
  api: { type: string; baseUrl: string };
  keyUrl: string;
  models: string[];
  liveModels: string[];
  voices: string[];
}

/** `routed`: the chat model thinks and the live model reads its reply; `live`: the live model alone; `auto`: the live model decides per utterance. */
export type VoiceBrain = "routed" | "live" | "auto";
