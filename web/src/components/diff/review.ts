// Line comments and Approve in the diff view (diff.md section 9). Only a view that is given a `ReviewConfig` has them.

export type Side = "new" | "old";

export interface ReviewComment {
  path: string;
  line: number;
  side: Side;
  text: string;
}

/** What the page that owns the diff does with the comments. */
export interface ReviewConfig {
  /** Why Approve is off, or "" when it is on. Without `approve` there is no Approve button. */
  approveOff?: string;
  /** Send the comments (to the worker, the conversation or the ticket); the answer is the line the bar says. */
  send: (comments: ReviewComment[]) => Promise<string>;
  approve?: () => Promise<void>;
  /** The label of the Send button (default "Send to worker") and what it says it does. */
  sendLabel?: string;
  sendTitle?: string;
}

export const MAX_COMMENT = 300;

export const keyOf = (path: string, line: number, side: Side) => `${path}\u0000${side}\u0000${line}`;

/** What the line of a diff is commented as: a removed line by its old number, any other by its new one. */
export function target(line: { kind: string; old: number | null; new: number | null }): { line: number; side: Side } | null {
  if (line.kind === "del") return line.old === null ? null : { line: line.old, side: "old" };
  return line.new === null ? null : { line: line.new, side: "new" };
}

/** The state DiffView hands its files: the saved comments, the line being edited, and the actions. */
export interface Notes {
  comments: Record<string, ReviewComment>;
  editing: string | null;
  open: (key: string) => void;
  save: (c: ReviewComment) => void;
  cancel: () => void;
  remove: (key: string) => void;
}
