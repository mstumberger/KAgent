// PDFs on a message (ocr.md section 12.8): the upload (an artifact), the chips of the composer, and the blocks the daemon stored in a message.
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "./api";

export const MAX_DOCUMENTS = 3;
export const MAX_PDF_BYTES = 40 * 1024 * 1024;

export function isPdf(file: File): boolean {
  return file.type === "application/pdf" || (!file.type && /\.pdf$/i.test(file.name));
}

/** The PDFs in a clipboard or drop transfer. */
export function pdfFiles(list: FileList | DataTransferItemList | null | undefined): File[] {
  const out: File[] = [];
  if (!list) return out;
  for (let i = 0; i < list.length; i += 1) {
    const entry = list[i];
    const file = entry instanceof File ? entry : entry.kind === "file" ? entry.getAsFile() : null;
    if (file && isPdf(file)) out.push(file);
  }
  return out;
}

/** Why a PDF cannot be attached, or null. */
export function pdfRefusal(file: File, already: number): string | null {
  if (already >= MAX_DOCUMENTS) return `A message takes at most ${MAX_DOCUMENTS} PDFs: remove one first.`;
  if (file.size > MAX_PDF_BYTES) return "That PDF is over 40 MB: send a smaller one.";
  return null;
}

/** `POST /api/sessions/:id/artifacts`: the answer is the artifact's id. */
export async function uploadDocument(sessionId: string, file: File): Promise<string> {
  const form = new FormData();
  form.append("file", file, file.name || "document.pdf");
  const res = await fetch(`/api/sessions/${sessionId}/artifacts`, { method: "POST", headers: { Authorization: `Bearer ${localStorage.getItem("kagent.token") ?? ""}` }, body: form });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(res.status, data?.error?.code ?? "unknown", data?.error?.message ?? res.statusText);
  return String((data as { id: string }).id);
}

/** One PDF of the composer: shown at once, sendable when `id` is set. */
export interface DocItem {
  key: string;
  name: string;
  bytes: number;
  id?: string;
}

/** The PDFs waiting in the composer of a session: added, uploaded, removed, taken for a send. Only PDFs are taken; other files are left to the other attachments. */
export function useComposerDocs(sessionId: string | null, onRefused: (text: string) => void) {
  const [items, setItems] = useState<DocItem[]>([]);
  const owner = useRef<string | null>(sessionId);
  const count = useRef(0);
  useEffect(() => {
    if (owner.current !== sessionId) {
      owner.current = sessionId;
      setItems([]);
    }
  }, [sessionId]);
  const add = useCallback(
    (files: File[]) => {
      if (!sessionId) return;
      let have = items.length;
      for (const file of files.filter(isPdf)) {
        const why = pdfRefusal(file, have);
        if (why) {
          onRefused(why);
          continue;
        }
        have += 1;
        const key = `d${(count.current += 1)}`;
        setItems((cur) => [...cur, { key, name: file.name || "document.pdf", bytes: file.size }]);
        uploadDocument(sessionId, file).then(
          (id) => setItems((cur) => cur.map((d) => (d.key === key ? { ...d, id } : d))),
          (e) => {
            setItems((cur) => cur.filter((d) => d.key !== key));
            onRefused(e instanceof Error ? e.message : String(e));
          },
        );
      }
    },
    [sessionId, items.length, onRefused],
  );
  const remove = useCallback((key: string) => setItems((cur) => cur.filter((d) => d.key !== key)), []);
  const clear = useCallback(() => setItems([]), []);
  const restore = useCallback((back: DocItem[]) => setItems(back), []);
  return { items, add, remove, clear, restore, uploading: items.some((d) => !d.id) };
}

/** A document block of a stored message (the daemon wrote it): the name, what it says about the reading, and the text inside. */
export interface DocBlock {
  n: number;
  name: string;
  summary: string;
  body: string;
}

const OPEN = /^\[document (\d+) "(.*)", artifact [A-Za-z0-9]+(?:, (\d+ pages?)\]|: (not read: .*)\])$/;

/** The typed text of a user message and the blocks after it. A message without a block gives its text back whole. */
export function splitDocuments(content: string): { typed: string; blocks: DocBlock[] } {
  if (!content.includes("[document ")) return { typed: content, blocks: [] };
  const lines = content.split("\n");
  const blocks: DocBlock[] = [];
  let typedEnd = lines.length;
  for (let i = 0; i < lines.length; i += 1) {
    const m = OPEN.exec(lines[i]);
    if (!m) continue;
    if (blocks.length === 0) typedEnd = i;
    if (m[4]) {
      blocks.push({ n: Number(m[1]), name: m[2], summary: m[4], body: "" });
      continue;
    }
    let end = i + 1;
    while (end < lines.length && lines[end] !== `[end of document ${m[1]}]`) end += 1;
    blocks.push({ n: Number(m[1]), name: m[2], summary: m[3], body: lines.slice(i + 1, end).join("\n") });
    i = end;
  }
  return { typed: lines.slice(0, typedEnd).join("\n").trimEnd(), blocks };
}
