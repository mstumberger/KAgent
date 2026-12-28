// The draft of the model dialog (models.md section 7.5): what its fields hold, how the
// Smart switch fills and empties them, the checks of the server in its order (section
// 4), and the one request of Save. A .ts file, so the component files export components only.
import type { Capabilities, CapabilitiesPatch, MediaPrice, Medium, ModelConfigPatch, ModelRow, ResolvedModelConfig, TokenPrice } from "../../../api";
import { MEDIA } from "../../../api";
import { bareId } from "./present";

export type Field = "id" | "contextWindow" | "maxOutputTokens" | "reasoningLevels" | "reasoningPatches" | "price" | "tokenPrice";

export interface DraftError {
  field: Field;
  message: string;
}

/** What a toggle or the list of levels holds: a value that differs from the built-in one. */
export type Held = "supportsImage" | "supportsToolCall" | "supportsJsonSchema" | "reasoningLevels";

export interface ModelDraft {
  id: string;
  smart: boolean;
  /** Empty: inherit (Smart on). */
  contextWindow: string;
  maxOutputTokens: string;
  supportsImage: boolean;
  supportsToolCall: boolean;
  supportsJsonSchema: boolean;
  roles: string[];
  /** The model's own API format; empty: the provider's (models.md section 11). */
  apiType: string;
  levels: string[];
  /** What the model takes and makes, besides pictures in (that one is `supportsImage`): the kinds switched on (media.md section 1). */
  capInput: Medium[];
  capOutput: Medium[];
  /** JSON text; empty: inherit. */
  mapping: string;
  held: Held[];
  /** What a picture costs (media.md section 8.1): an empty amount is no price. */
  price: { unit: "image" | "megapixel"; amount: string; currency: string };
  /** What the model's tokens cost per million (spend.md section 1): empty input and output is no price of the owner's. */
  tokenPrice: { input: string; output: string; cacheRead: string; cacheWrite: string; currency: string };
}

/** What `PUT /api/providers/:id` carries for the model. */
export interface SaveBody {
  addModels?: { id: string }[];
  removeModels?: string[];
  models: { id: string; enabled?: boolean; smart: boolean; roles?: string[]; apiType: string | null; config: ModelConfigPatch; capabilities?: CapabilitiesPatch }[];
}

export interface SavePlan {
  error?: DraftError;
  body: SaveBody;
}

/** The defaults of config.md section 3, before the rules: what a model that is not saved yet shows. */
export const DEFAULTS: ResolvedModelConfig = {
  enabled: true,
  contextWindow: 128_000,
  maxOutputTokens: 8_192,
  supportsToolCall: true,
  supportsImage: false,
  reasoningLevels: [],
  reasoningPatches: {},
  supportsLive: false,
  supportsJsonSchema: false,
  liveProtocol: null,
  requestPatch: {},
  roles: ["chat"],
};

export const baseOf = (inherited: ResolvedModelConfig | null): ResolvedModelConfig => inherited ?? DEFAULTS;

const HELD: Held[] = ["supportsImage", "supportsToolCall", "supportsJsonSchema", "reasoningLevels"];
const schemaOf = (c: ResolvedModelConfig) => c.supportsJsonSchema ?? false;
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const mappingText = (config: ResolvedModelConfig) => (Object.keys(config.reasoningPatches).length ? JSON.stringify(config.reasoningPatches, null, 2) : "");

const priceDraft = (p: MediaPrice | undefined): ModelDraft["price"] => ({ unit: p?.unit === "megapixel" ? "megapixel" : "image", amount: p?.amount ?? "", currency: p?.currency ?? "USD" });

/** The owner's price of the draft: none while the amount is empty. */
const priceOf = (draft: ModelDraft): MediaPrice | undefined => (draft.price.amount.trim() === "" ? undefined : { unit: draft.price.unit, amount: draft.price.amount.trim(), currency: draft.price.currency.trim() });

const tokenDraft = (p: TokenPrice | undefined): ModelDraft["tokenPrice"] => ({ input: p?.inputPerMTok ?? "", output: p?.outputPerMTok ?? "", cacheRead: p?.cacheReadPerMTok ?? "", cacheWrite: p?.cacheWritePerMTok ?? "", currency: p?.currency ?? "USD" });

/** The owner's token price of the draft: none while input and output are empty; an empty cache field has no price of its own. */
export const tokenPriceOf = (draft: ModelDraft): TokenPrice | undefined => {
  const t = draft.tokenPrice;
  if (t.input.trim() === "" && t.output.trim() === "") return undefined;
  const cache = (key: "cacheReadPerMTok" | "cacheWritePerMTok", text: string) => (text.trim() === "" ? {} : { [key]: text.trim() });
  return { inputPerMTok: t.input.trim(), outputPerMTok: t.output.trim(), ...cache("cacheReadPerMTok", t.cacheRead), ...cache("cacheWritePerMTok", t.cacheWrite), currency: t.currency.trim() };
};

/** The empty form of "Add model". */
export function emptyDraft(id = ""): ModelDraft {
  return { id, smart: true, contextWindow: "", maxOutputTokens: "", supportsImage: DEFAULTS.supportsImage, supportsToolCall: DEFAULTS.supportsToolCall, supportsJsonSchema: false, roles: [], apiType: "", levels: [], capInput: ["text"], capOutput: ["text"], mapping: "", held: [], price: { unit: "image", amount: "", currency: "USD" }, tokenPrice: tokenDraft(undefined) };
}

/** The stored values. Smart: the fields hold what the patch holds, the rest shows what is effective. */
export function draftOf(model: ModelRow): ModelDraft {
  const p = model.config;
  const manual = !model.smart;
  return {
    id: model.id,
    smart: model.smart,
    contextWindow: p.contextWindow !== undefined ? String(p.contextWindow) : manual ? String(model.effective.contextWindow) : "",
    maxOutputTokens: p.maxOutputTokens !== undefined ? String(p.maxOutputTokens) : manual ? String(model.effective.maxOutputTokens) : "",
    supportsImage: model.effective.supportsImage,
    supportsToolCall: model.effective.supportsToolCall,
    supportsJsonSchema: schemaOf(model.effective),
    roles: model.roles.filter((r) => r !== "image" && r !== "decision"),
    apiType: model.apiType ?? "",
    levels: [...model.effective.reasoningLevels],
    capInput: (model.effectiveCapabilities?.input ?? ["text"]).filter((k) => k !== "image"),
    capOutput: model.effectiveCapabilities?.output ?? ["text"],
    mapping: p.reasoningPatches ? JSON.stringify(p.reasoningPatches, null, 2) : "",
    held: HELD.filter((field) => manual || p[field] !== undefined),
    price: priceDraft(model.capabilities?.price),
    tokenPrice: tokenDraft(model.capabilities?.tokenPrice),
  };
}

/** The Smart switch (models.md section 7.5). Off: the built-in values become the values of the fields. On: every field that equals the built-in value stops being an override. */
export function setSmart(draft: ModelDraft, smart: boolean, inherited: ResolvedModelConfig | null): ModelDraft {
  const base = baseOf(inherited);
  if (smart === draft.smart) return draft;
  if (!smart) {
    return {
      ...draft,
      smart,
      contextWindow: draft.contextWindow || String(base.contextWindow),
      maxOutputTokens: draft.maxOutputTokens || String(base.maxOutputTokens),
      mapping: draft.mapping || mappingText(base),
      held: HELD,
    };
  }
  let parsed: unknown;
  try {
    parsed = draft.mapping.trim() ? JSON.parse(draft.mapping) : undefined;
  } catch {
    parsed = undefined;
  }
  return {
    ...draft,
    smart,
    contextWindow: Number(draft.contextWindow) === base.contextWindow ? "" : draft.contextWindow,
    maxOutputTokens: Number(draft.maxOutputTokens) === base.maxOutputTokens ? "" : draft.maxOutputTokens,
    mapping: parsed !== undefined && same(parsed, base.reasoningPatches) ? "" : draft.mapping,
    held: HELD.filter((field) => !same(field === "reasoningLevels" ? draft.levels : draft[field], field === "supportsJsonSchema" ? schemaOf(base) : base[field])),
  };
}

/** One of the two toggles: an override while it differs from the built-in value. */
export function toggleOf(draft: ModelDraft, field: "supportsImage" | "supportsToolCall" | "supportsJsonSchema", inherited: ResolvedModelConfig | null): ModelDraft {
  const value = !draft[field];
  const base = baseOf(inherited);
  const held = value === (field === "supportsJsonSchema" ? schemaOf(base) : base[field]) ? draft.held.filter((f) => f !== field) : draft.held.includes(field) ? draft.held : [...draft.held, field];
  return { ...draft, [field]: value, held };
}

/** The list of levels after an edit: an override while it differs from the built-in list. */
export function levelsOf(draft: ModelDraft, levels: string[], inherited: ResolvedModelConfig | null): ModelDraft {
  const differs = !same(levels, baseOf(inherited).reasoningLevels);
  const held: Held[] = draft.held.includes("reasoningLevels") ? draft.held : [...draft.held, "reasoningLevels"];
  return { ...draft, levels, held: differs ? held : draft.held.filter((f) => f !== "reasoningLevels") };
}

/** One kind switched on or off in "Accepts" (`input`: pictures in are the "Accepts images" switch) or "Makes". */
export function kindOf(draft: ModelDraft, side: "capInput" | "capOutput", kind: Medium): ModelDraft {
  const on = draft[side].includes(kind);
  const list = on ? draft[side].filter((k) => k !== kind) : [...draft[side], kind];
  return { ...draft, [side]: MEDIA.filter((k) => list.includes(k)) };
}

/** The capabilities the draft says, as the owner's override: only what differs from `base` (nothing the owner set). */
export function capsPatch(draft: ModelDraft, base: Capabilities | null): CapabilitiesPatch {
  const input = MEDIA.filter((k) => (k === "image" ? draft.supportsImage : draft.capInput.includes(k)));
  const output = MEDIA.filter((k) => draft.capOutput.includes(k));
  const baseIn = base?.input ?? ["text"];
  const baseOut = base?.output ?? ["text"];
  const price = priceOf(draft);
  const tokenPrice = tokenPriceOf(draft);
  return { ...(same(input, baseIn) ? {} : { input }), ...(same(output, baseOut) ? {} : { output }), ...(price ? { price } : {}), ...(tokenPrice ? { tokenPrice } : {}) };
}

const whole = (text: string): number | null => (/^\d+$/.test(text.trim()) && Number.isSafeInteger(Number(text)) && Number(text) > 0 ? Number(text) : null);
const fail = (field: Field, message: string): SavePlan => ({ error: { field, message }, body: { models: [] } });

/**
 * The checks of the server, in its order (models.md section 4), then the request. A
 * model whose id changes is replaced in the same request: the API has no other way to
 * name a new id (`addModels`, then `removeModels`).
 */
export function planSave(draft: ModelDraft, opts: { model?: ModelRow; ids: string[]; inherited: ResolvedModelConfig | null; initial?: ModelDraft; rolesTouched?: boolean }): SavePlan {
  const id = draft.id.trim();
  const replace = !!opts.model && id !== opts.model.id;
  if (!opts.model || replace) {
    if (!id || id.length > 200 || /\s/.test(id)) return fail("id", "1 to 200 characters, without whitespace.");
    if (opts.ids.some((other) => other !== opts.model?.id && bareId(other) === bareId(id))) return fail("id", "The provider already has this model.");
  }
  const contextWindow = whole(draft.contextWindow);
  if (!draft.smart && contextWindow === null) return fail("contextWindow", "Required: a whole number above 0.");
  if (contextWindow === null && draft.contextWindow.trim() !== "") return fail("contextWindow", "A whole number above 0.");
  const maxOutputTokens = whole(draft.maxOutputTokens);
  if (!draft.smart && maxOutputTokens === null) return fail("maxOutputTokens", "Required: a whole number above 0.");
  if (maxOutputTokens === null && draft.maxOutputTokens.trim() !== "") return fail("maxOutputTokens", "A whole number above 0.");
  const price = priceOf(draft);
  if (price && !/^\d{1,7}(\.\d{1,6})?$/.test(price.amount)) return fail("price", "An amount like 0.04: digits with up to 6 decimals.");
  if (price && !/^[A-Z]{3}$/.test(price.currency)) return fail("price", "A currency of three capital letters, like USD or EUR.");
  const tokenPrice = tokenPriceOf(draft);
  const amount = /^\d{1,7}(\.\d{1,6})?$/;
  if (tokenPrice && (!amount.test(tokenPrice.inputPerMTok) || !amount.test(tokenPrice.outputPerMTok))) return fail("tokenPrice", "Input and output both: amounts like 2.50, digits with up to 6 decimals.");
  if (tokenPrice && [tokenPrice.cacheReadPerMTok, tokenPrice.cacheWritePerMTok].some((a) => a !== undefined && !amount.test(a))) return fail("tokenPrice", "A cache price is an amount like 0.25, or empty.");
  if (tokenPrice && !/^[A-Z]{3}$/.test(tokenPrice.currency)) return fail("tokenPrice", "A currency of three capital letters, like USD or EUR.");
  const levels = draft.levels.map((l) => l.trim());
  if (levels.some((l) => l === "")) return fail("reasoningLevels", "No blank level.");
  if (new Set(levels).size !== levels.length) return fail("reasoningLevels", "No repeated level.");
  // The levels the model ends with: its own list, or the built-in one.
  const effective = draft.smart && !draft.held.includes("reasoningLevels") ? baseOf(opts.inherited).reasoningLevels : levels;
  let patches: Record<string, unknown> | null = null;
  if (draft.mapping.trim() !== "") {
    let parsed: unknown;
    try {
      parsed = JSON.parse(draft.mapping);
    } catch {
      return fail("reasoningPatches", "Not JSON. Write an object: a level and the patch for it.");
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return fail("reasoningPatches", "An object: a level and the patch for it.");
    patches = parsed as Record<string, unknown>;
    const unknown = Object.keys(patches).find((level) => !effective.includes(level));
    if (unknown !== undefined) return fail("reasoningPatches", `"${unknown}" is not one of the levels (${effective.join(", ") || "none"}).`);
    if (Object.values(patches).some((v) => typeof v !== "object" || v === null || Array.isArray(v))) return fail("reasoningPatches", "Every value is an object: the patch of its level.");
  }
  const held = (field: Held) => draft.held.includes(field);
  const config: ModelConfigPatch = draft.smart
    ? {
        ...(contextWindow !== null ? { contextWindow } : {}),
        ...(maxOutputTokens !== null ? { maxOutputTokens } : {}),
        ...(held("supportsToolCall") ? { supportsToolCall: draft.supportsToolCall } : {}),
        ...(held("supportsImage") ? { supportsImage: draft.supportsImage } : {}),
        ...(held("supportsJsonSchema") ? { supportsJsonSchema: draft.supportsJsonSchema } : {}),
        ...(held("reasoningLevels") ? { reasoningLevels: levels } : {}),
        ...(patches ? { reasoningPatches: patches } : {}),
      }
    : {
        contextWindow: contextWindow ?? 0,
        maxOutputTokens: maxOutputTokens ?? 0,
        reasoningLevels: levels,
        supportsToolCall: draft.supportsToolCall,
        supportsImage: draft.supportsImage,
        supportsJsonSchema: draft.supportsJsonSchema,
        ...(patches ? { reasoningPatches: patches } : {}),
      };
  // Roles are sent only when the owner changed them: a role sent pins the model's jobs (they stop following its capabilities).
  const rolesChanged = replace || (opts.model ? !opts.initial || !same([...draft.roles].sort(), [...opts.initial.roles].sort()) : !!opts.rolesTouched);
  // The capabilities likewise: only when a kind was switched, and as the difference from what the list and the id say.
  const capsChanged =
    (replace && Object.keys(opts.model?.capabilities ?? {}).length > 0) ||
    (!opts.initial
      ? !same(draft.capOutput, ["text"]) || !same(draft.capInput, ["text"]) || !!price || !!tokenPrice
      : !same(draft.capInput, opts.initial.capInput) || !same(draft.capOutput, opts.initial.capOutput) || draft.supportsImage !== opts.initial.supportsImage || !same(draft.price, opts.initial.price) || !same(draft.tokenPrice, opts.initial.tokenPrice));
  const capabilities = capsChanged ? capsPatch(draft, opts.model?.inheritedCapabilities ?? null) : undefined;
  return {
    body: {
      ...(replace && opts.model ? { addModels: [{ id }], removeModels: [opts.model.id] } : !opts.model ? { addModels: [{ id }] } : {}),
      models: [{ id, ...(replace && opts.model ? { enabled: opts.model.enabled } : {}), smart: draft.smart, ...(rolesChanged ? { roles: draft.roles } : {}), apiType: draft.apiType || null, config, ...(capabilities ? { capabilities } : {}) }],
    },
  };
}
