// An Artifact in chat (docs/specs/media.md section 2): an image with a full view, or an audio player, in a box whose size is known from the
// marker before anything is fetched (the transcript is windowed: a card that grows after it loaded would move the list). Under it what made
// it, Save (the browser writes the file) and, only when Telegram is paired and only on the click, "Send to Telegram".
import { useEffect, useState } from "react";
import { api } from "../api";
import { artifactMeta, artifactUrl, holdArtifactUrl, releaseArtifactUrl, saveName, type Artifact, type Marker } from "../artifacts";
import { useOverlay } from "../router/overlays";
import Icon from "./Icon";
import RecipeDialog, { recipeFrom } from "../settings/sections/models/RecipeDialog";
import { notify } from "./toasts";
import "./artifact.css";

/** Whether a chat is paired (asked once per page; an older daemon without the route says no). */
let paired: Promise<boolean> | null = null;
function telegramPaired(): Promise<boolean> {
  paired ??= api.get<{ paired?: boolean }>("/api/telegram").then(
    (r) => !!r.paired,
    () => false,
  );
  return paired;
}

type Loaded<T> = { key: string; value: T } | { key: string; failed: true } | null;

function useLoaded<T>(key: string, load: () => Promise<T>): T | "failed" | null {
  const [got, setGot] = useState<Loaded<T>>(null);
  useEffect(() => {
    let live = true;
    load().then(
      (value) => live && setGot({ key, value }),
      () => live && setGot({ key, failed: true }),
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  if (!got || got.key !== key) return null;
  return "failed" in got ? "failed" : got.value;
}

const BOX = 320;

/** A video's box: 16:9 at most 320 wide, 9:16 at most 320 high. */
function videoBox(aspect: string | undefined): { width: number; height: number } {
  return aspect === "9:16" ? { width: 180, height: 320 } : { width: BOX, height: 180 };
}

export default function ArtifactCard({ sessionId, marker, fromJob = false }: { sessionId: string | null; marker: Marker; fromJob?: boolean }) {
  const key = `${sessionId}/${marker.id}`;
  const meta = useLoaded<Artifact>(key, () => (sessionId ? artifactMeta(sessionId, marker.id) : Promise.reject(new Error("no session"))));
  const url = useLoaded<string>(key, () => (sessionId ? artifactUrl(sessionId, marker.id) : Promise.reject(new Error("no session"))));
  const telegram = useLoaded<boolean>("telegram", telegramPaired);
  // A video's file (up to 100 MB in memory) lives as long as a card shows it.
  useEffect(() => {
    if (marker.kind !== "video" || !sessionId) return;
    holdArtifactUrl(sessionId, marker.id);
    return () => {
      releaseArtifactUrl(sessionId, marker.id);
    };
  }, [marker.kind, marker.id, sessionId]);
  const [open, setOpen] = useState(false);
  const [sending, setSending] = useState(false);
  const [recipe, setRecipe] = useState(false);
  useOverlay(open, () => setOpen(false));
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);

  const m = meta && meta !== "failed" ? meta : null;
  const src = url && url !== "failed" ? url : null;
  const width = marker.w || m?.width || BOX;
  const height = marker.h || m?.height || BOX;
  const shown = Math.min(BOX, width);
  const made = m ? [m.madeBy.model, m.madeBy.provider].filter(Boolean).join(" / ") : "";

  const send = () => {
    if (!sessionId || sending) return;
    setSending(true);
    api.post<{ sent: boolean }>(`/api/sessions/${sessionId}/artifacts/${marker.id}/telegram`, {}).then(
      () => notify("Sent to Telegram."),
      (e: unknown) => notify(e instanceof Error ? e.message : String(e)),
    ).finally(() => setSending(false));
  };

  return (
    <figure className={`artifact artifact--${marker.kind}`} data-artifact={marker.id} aria-label={marker.kind === "image" ? "Generated image" : marker.kind === "video" ? "Video" : "Audio"}>
      {marker.kind === "video" ? (
        <div className="artifact-video" style={videoBox(marker.aspect ?? m?.aspect)}>
          {src ? <video controls preload="metadata" src={src} aria-label="Video" /> : <span className="artifact-wait" aria-hidden="true" />}
        </div>
      ) : marker.kind === "image" ? (
        <button type="button" className="artifact-image" aria-label={`Open image ${width} by ${height}`} disabled={!src} onClick={() => setOpen(true)} style={{ width: shown, aspectRatio: `${width} / ${height}` }}>
          {src ? <img src={src} alt={m?.prompt ?? "generated image"} width={width} height={height} /> : <span className="artifact-wait" aria-hidden="true" />}
        </button>
      ) : (
        <div className="artifact-audio">
          {src ? <audio controls preload="metadata" src={src} aria-label="Audio" /> : <span className="artifact-wait" aria-hidden="true" />}
        </div>
      )}
      <figcaption className="artifact-meta">
        <span className="artifact-made" title={m?.prompt ?? ""}>
          {m ? (made ? `Made by ${made}` : m.name ?? "Uploaded") : " "}
          {m?.prompt ? <span className="artifact-prompt"> - {m.prompt}</span> : null}
        </span>
        <span className="artifact-actions">
          {m && src && (
            <a className="artifact-btn" href={src} download={saveName(m)} aria-label="Save">
              <Icon name="download" size={14} /> Save
            </a>
          )}
          {m && m.prompt && m.madeBy.provider !== "upload" && !fromJob && marker.kind !== "video" && (
            <button type="button" className="artifact-btn" onClick={() => setRecipe(true)}>
              Save as recipe
            </button>
          )}
          {m && telegram === true && (
            <button type="button" className="artifact-btn" onClick={send} disabled={sending}>
              Send to Telegram
            </button>
          )}
        </span>
      </figcaption>
      {recipe && m?.prompt && (
        <RecipeDialog
          initial={recipeFrom(marker.kind === "audio" ? "create_audio" : "create_image", m.prompt, m.width && m.height ? `${m.width}x${m.height}` : undefined)}
          onClose={() => setRecipe(false)}
          onSaved={() => {
            setRecipe(false);
            notify("Saved as a recipe. It is on the Skills page too.");
          }}
        />
      )}
      {open && src && (
        <div className="lightbox" role="dialog" aria-modal="true" aria-label="Image" onClick={() => setOpen(false)}>
          <img src={src} alt="full size" />
          <button type="button" className="lightbox-close" aria-label="Close" onClick={() => setOpen(false)}>
            <Icon name="close" size={18} />
          </button>
        </div>
      )}
    </figure>
  );
}
