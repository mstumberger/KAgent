// "Free GPU and memory" and what came of it (docs/specs/resources.md section 4). Busy models are skipped; a second button, which
// names them, frees those too.
import { useState } from "react";
import { api, ApiError } from "../api";
import { cameBack, gb, type Outcome } from "./api";
import "./resources.css";

export default function FreeButton({ onDone }: { onDone?: () => void }) {
  const [out, setOut] = useState<Outcome | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (force: boolean) => {
    setBusy(true);
    setError("");
    try {
      setOut(await api.post<Outcome>("/api/resources/free", { force }));
      onDone?.();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  // Only what force would free: a program KAgent runs now is never interrupted by it.
  const interruptible = out ? out.skipped.filter((s) => out.after.held.some((h) => h.name === s.name && h.freeable)) : [];
  return (
    <div className="fr-run">
      <button type="button" className="fr-free" disabled={busy} onClick={() => void run(false)}>
        {busy ? "Freeing..." : "Free GPU and memory"}
      </button>
      {error && (
        <div className="hc-error" role="alert">
          {error}
        </div>
      )}
      {out && (
        <div className="fr-result" role="status">
          <div className="fr-back">{out.freed.length > 0 ? `Freed ${out.freed.map((f) => f.name).join(", ")}: ${cameBack(out)} came back.` : "Nothing was freed."}</div>
          {out.skipped.map((s) => (
            <div key={s.name} className="hint fr-skipped">
              Skipped {s.name}: {s.why}
            </div>
          ))}
          {out.failed.map((s) => (
            <div key={s.name} className="bad-text fr-failed">
              Failed {s.name}: {s.why}
            </div>
          ))}
          {(out.after.memory.swapUsedMb ?? 0) > 0 && <div className="hint">{gb(out.after.memory.swapUsedMb)} of swap is still in use. What KAgent did not free belongs to other programs.</div>}
          {interruptible.length > 0 && (
            <button type="button" className="fr-force" disabled={busy} onClick={() => void run(true)}>
              Interrupt and free {interruptible.map((s) => s.name).join(", ")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
