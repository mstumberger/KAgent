// The routes of the allow list of commands (allow-list.md section 6): the owner's only. The daemon checks every entry; a
// refusal comes back as the error's message, word for word.
import { api } from "../../api";

export type Pattern =
  | { kind: "literal"; value: string }
  | { kind: "oneOf"; values: string[] }
  | { kind: "integer"; min: number; max: number }
  | { kind: "path"; under: string }
  | { kind: "name" };

export type PatternKind = Pattern["kind"];

export interface Rest {
  pattern: Pattern;
  max: number;
}

export interface EntryInput {
  program: string;
  args: Pattern[];
  rest: Rest | null;
  note: string;
}

export interface AllowEntry extends EntryInput {
  id: string;
  source: "owner" | "card" | "migrated";
  addedAt: string;
  uses: number;
  lastUsed: string | null;
  /** The entry in words, made by the daemon. */
  words: string;
  /** False: the entry failed the checks when it was read, and never matches. */
  active: boolean;
  refused: string | null;
}

export interface NotCarried {
  tool: string;
  prefix: string;
  reason: string;
}

export interface AllowView {
  entries: AllowEntry[];
  notCarried: NotCarried[];
  migratedAt: string | null;
}

export interface CheckResult {
  entry: string | null;
  reason: string;
  runs?: string[];
}

export const allowApi = {
  view: () => api.get<AllowView>("/api/allow-list"),
  add: (e: EntryInput) => api.post<AllowEntry>("/api/allow-list", e),
  edit: (id: string, e: EntryInput) => api.put<AllowEntry>(`/api/allow-list/${encodeURIComponent(id)}`, e),
  remove: (id: string) => api.del<void>(`/api/allow-list/${encodeURIComponent(id)}`),
  check: (command: string) => api.post<CheckResult>("/api/allow-list/check", { command }),
};

export const KINDS: { kind: PatternKind; label: string }[] = [
  { kind: "literal", label: "exactly" },
  { kind: "oneOf", label: "one of" },
  { kind: "integer", label: "a whole number" },
  { kind: "path", label: "a path under" },
  { kind: "name", label: "a simple name" },
];

export function blank(kind: PatternKind): Pattern {
  switch (kind) {
    case "literal":
      return { kind, value: "" };
    case "oneOf":
      return { kind, values: [] };
    case "integer":
      return { kind, min: 0, max: 100 };
    case "path":
      return { kind, under: "" };
    case "name":
      return { kind };
  }
}

export const SOURCE: Record<AllowEntry["source"], string> = { owner: "added by you", card: "from a card's Always", migrated: "carried over from an Always rule" };
