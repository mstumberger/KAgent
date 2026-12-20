// Artifacts (docs/specs/media.md section 2): the marker line a tool result ends with, the description and the file of an artifact
// (the routes need the bearer token, which an <img> or <audio> cannot send, so the file is fetched into an object URL once).
import { ApiError } from "./api";

export interface Artifact {
  id: string;
  kind: "image" | "audio" | "video" | "document";
  mime: string;
  bytes: number;
  width?: number;
  height?: number;
  seconds?: number;
  madeBy: { provider: string; model: string };
  prompt?: string;
  at: string;
  name?: string;
  /** A video's aspect ratio (`16:9`, `9:16`): the card's box. */
  aspect?: string;
}

/** What a marker says before the description is fetched: enough to reserve the box. */
export interface Marker {
  id: string;
  kind: "image" | "audio" | "video";
  w: number;
  h: number;
  s: number | null;
  /** Video: `16:9` or `9:16`. */
  aspect?: string;
}

const LINE = /^::artifact\{(.*)\}$/;
const ID = /^[A-Za-z0-9]{1,64}$/;

/** The markers of a tool result and the text without them. A line that is not a well-formed marker stays text. */
export function splitMarkers(content: string): { markers: Marker[]; text: string } {
  if (!content.includes("::artifact{")) return { markers: [], text: content };
  const markers: Marker[] = [];
  const rest: string[] = [];
  for (const line of content.split("\n")) {
    const m = LINE.exec(line.trim());
    const attrs = m ? Object.fromEntries([...m[1].matchAll(/([a-z]+)="([^"]*)"/g)].map((x) => [x[1], x[2]])) : null;
    if (attrs && ID.test(attrs.id ?? "") && (attrs.kind === "image" || attrs.kind === "audio" || attrs.kind === "video")) {
      const aspect = attrs.aspect === "9:16" || attrs.aspect === "16:9" ? attrs.aspect : undefined;
      markers.push({ id: attrs.id, kind: attrs.kind, w: Number(attrs.w) || 0, h: Number(attrs.h) || 0, s: attrs.s ? Number(attrs.s) || null : null, aspect });
    } else rest.push(line);
  }
  return { markers, text: rest.join("\n").trim() };
}

function token(): string {
  return localStorage.getItem("kagent.token") ?? "";
}

const metas = new Map<string, Promise<Artifact>>();
const files = new Map<string, Promise<string>>();

export function artifactMeta(sessionId: string, id: string): Promise<Artifact> {
  const key = `${sessionId}/${id}`;
  let p = metas.get(key);
  if (!p) {
    p = fetch(`/api/sessions/${sessionId}/artifacts/${id}/meta`, { headers: { Authorization: `Bearer ${token()}` } }).then(async (res) => {
      if (!res.ok) throw new Error(`artifact ${res.status}`);
      return (await res.json()) as Artifact;
    });
    metas.set(key, p);
    p.catch(() => metas.delete(key));
  }
  return p;
}

/** The stored file as an object URL, fetched once. */
export function artifactUrl(sessionId: string, id: string): Promise<string> {
  const key = `${sessionId}/${id}`;
  let p = files.get(key);
  if (!p) {
    p = fetch(`/api/sessions/${sessionId}/artifacts/${id}`, { headers: { Authorization: `Bearer ${token()}` } }).then(async (res) => {
      if (!res.ok) throw new Error(`artifact ${res.status}`);
      return URL.createObjectURL(await res.blob());
    });
    files.set(key, p);
    p.catch(() => files.delete(key));
  }
  return p;
}

/** Cards that show a file now (media jobs review S6): a video's object URL is revoked when the last card showing it goes. */
const holders = new Map<string, number>();

/** A card shows the file of `id`: counted until `releaseArtifactUrl`. */
export function holdArtifactUrl(sessionId: string, id: string): void {
  const key = `${sessionId}/${id}`;
  holders.set(key, (holders.get(key) ?? 0) + 1);
}

/** A card that showed the file is gone: the last one revokes the object URL and forgets it (fetched again if shown again). */
export function releaseArtifactUrl(sessionId: string, id: string): void {
  const key = `${sessionId}/${id}`;
  const left = (holders.get(key) ?? 1) - 1;
  if (left > 0) {
    holders.set(key, left);
    return;
  }
  holders.delete(key);
  const p = files.get(key);
  files.delete(key);
  p?.then((url) => URL.revokeObjectURL(url), () => undefined);
}

export const AUDIO_TYPES = ["audio/wav", "audio/x-wav", "audio/mpeg", "audio/mp3", "audio/ogg", "audio/webm", "audio/mp4", "audio/x-m4a", "audio/flac"];
export const MAX_AUDIO_BYTES = 24 * 1024 * 1024;

/** `POST /api/sessions/:id/artifacts`: one audio file; the answer is its description. */
export async function uploadAudio(sessionId: string, file: File): Promise<Artifact> {
  if (file.size > MAX_AUDIO_BYTES) throw new Error("That audio file is over 24 MB: send a smaller one.");
  const form = new FormData();
  form.append("file", file, file.name || "audio");
  const res = await fetch(`/api/sessions/${sessionId}/artifacts`, { method: "POST", headers: { Authorization: `Bearer ${token()}` }, body: form });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(res.status, data?.error?.code ?? "unknown", data?.error?.message ?? res.statusText);
  return data as Artifact;
}

/** The line the composer adds to the message so the model has the id of an uploaded file. */
export function audioLine(a: Artifact): string {
  const length = a.seconds ? `, ${a.seconds.toFixed(1)} s` : "";
  return `[audio file ${a.id}${length}${a.name ? `: ${a.name}` : ""}]`;
}

/** The file name Save proposes: what made it and the start of the id. */
export function saveName(a: Artifact): string {
  const ext = a.mime === "image/png" ? "png" : a.mime === "image/jpeg" ? "jpg" : a.mime === "audio/mpeg" ? "mp3" : a.mime === "video/mp4" ? "mp4" : a.mime.split("/")[1]?.replace("x-", "") || "bin";
  const base = (a.name ?? `${a.madeBy.model || "artifact"}-${a.id.slice(0, 8)}`).replace(/[^A-Za-z0-9._-]+/g, "-");
  // A model id has dots too (`gemini-omni-1.2-flash`): only a name that already ends in this extension keeps it as it is.
  return base.toLowerCase().endsWith(`.${ext}`) ? base : `${base}.${ext}`;
}
