// Which diagrams of the open conversation offer "Edit" (diagrams.md section 13.2). In the chat's own chunk: nothing of the canvas.
import { createContext, useContext, useMemo, useSyncExternalStore } from "react";
import type { Message } from "../../api";
import { placed } from "./forgotten";

export interface Editable {
  session: string;
  /** The markers of the diagrams this conversation made: `<session>/<n>`. */
  made: ReadonlySet<string>;
}

export const DiagramChat = createContext<Editable | null>(null);

/** The canvas has room from this width of the window (below it the canvas and Flows change to their narrow layout). */
const WIDE = "(min-width: 761px)";
const query = () => (typeof window.matchMedia === "function" ? window.matchMedia(WIDE) : null);

function subscribe(notify: () => void) {
  const media = query();
  media?.addEventListener("change", notify);
  return () => {
    media?.removeEventListener("change", notify);
  };
}

/** The conversation to send an edit of diagram `id` to, or `null` when it is not offered. */
export function useEditable(id: string | undefined, type: string): string | null {
  const chat = useContext(DiagramChat);
  const wide = useSyncExternalStore(subscribe, () => query()?.matches ?? false);
  return chat && wide && id !== undefined && type === "flow" && chat.made.has(id) ? chat.session : null;
}

/** For the provider of a conversation; `null` for a subagent's (read-only). The same object while nothing changed. */
export function useEditableChat(session: string | null, readOnly: boolean, messages: Message[]): Editable | null {
  const ids = useMemo(
    () => messages.filter((m) => m.role === "tool" && m.toolName === "diagram_show" && !m.isError).flatMap((m) => placed(m.content)).join(" "),
    [messages],
  );
  return useMemo(() => (session && !readOnly ? { session, made: new Set(ids.split(" ")) } : null), [session, readOnly, ids]);
}
