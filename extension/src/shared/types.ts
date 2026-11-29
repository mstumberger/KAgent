// The messages between the parts of the extension, and the capture the daemon takes (docs/specs/extension.md section 6).

export type Kind = "selection" | "link" | "image" | "page" | "blocks";
export type Action = "ticket" | "ticket_and_start" | "ask" | "remember";

export interface Block {
  tag: string;
  text: string;
  markdown: string;
}

/** What the content script reads on the page in front of the owner. */
export interface Draft {
  kind: Kind;
  title: string;
  url: string;
  selection: string;
  markdown: string;
  fragmentUrl: string;
  linkUrl: string;
  imageUrl: string;
  /** The image itself, base64, when it was asked for and the browser let the page's script read it. */
  imageData: string;
  blocks: Block[];
}

/** The body of `POST /api/capture`. */
export interface CaptureBody {
  kind: Kind;
  title: string;
  url: string;
  selection?: string;
  markdown?: string;
  blocks?: Block[];
  fragmentUrl?: string;
  linkUrl?: string;
  imageUrl?: string;
  image?: { dataBase64: string };
  note?: string;
  project?: string;
  labels?: string[];
  action: Action;
  seenBy?: string;
  clientId?: string;
}

export interface Answer {
  id: string;
  action: Action;
  ticket: { key: string; url: string } | null;
  conversation: { id: string; url: string } | null;
  memory: { name: string; url: string } | null;
}

export interface Brain {
  providerId: string;
  provider: string;
  model: string;
  local: boolean;
}

export interface Projects {
  projects: string[];
  inbox: string;
  brain: Brain | null;
}

export type SendResult =
  | { status: "sent"; answer: Answer; message: string; url: string }
  | { status: "queued"; message: string }
  | { status: "refused"; message: string; code: string };

/** Content script to worker, and panel/options to worker. Every handler checks `sender.id`. */
export type ToWorker =
  | { type: "send"; body: CaptureBody; tabId: number | null }
  | { type: "projects" }
  | { type: "pair"; code: string; name: string }
  | { type: "unpair" }
  | { type: "status" }
  | { type: "startPicker"; tabId: number; draftId: string }
  | { type: "picked"; draftId: string; blocks: Block[] }
  | { type: "pickCancelled"; draftId: string }
  | { type: "flush" }
  | { type: "menu"; id: string; ctx: { selectionText: string; linkUrl: string; srcUrl: string }; tab: { id: number; url: string } };

/** Worker to the content script of a tab. */
export type ToContent =
  | { type: "collect"; ctx: { selectionText: string; linkUrl: string; srcUrl: string; wantImage: boolean } }
  | { type: "pick"; draftId: string }
  | { type: "toast"; text: string; url: string };

export interface Status {
  paired: boolean;
  extensionId: string;
  daemon: string;
  queued: number;
}

export interface Defaults {
  action: Action;
  project: string;
  lastProject: string;
}

export const MAX_TEXT_BYTES = 200 * 1024;
export const MAX_BLOCKS = 20;
export const QUEUE_LIMIT = 50;
export const DEFAULTS: Defaults = { action: "ticket", project: "", lastProject: "" };
