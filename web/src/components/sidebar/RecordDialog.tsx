// "Record for tests" (agent-loop.md G.2): says what is stored, switches the recording of one conversation and exports it. The
// export leaves out the owner's own words unless the box under it is ticked (that is the confirmation).
import { useState } from "react";
import { getRecording, type SessionMeta } from "../../sessionApi";
import Dialog from "../../settings/dialog";
import { setRecording } from "./store";
import "./record.css";

/** What is stored, in words. Also the line the tests look for. */
export const STORED =
  "Each model request of this conversation (its messages and the names of the tools offered), the model's answers and every tool's result are kept in a file on this computer, under the recordings folder of KAgent's data. Your own words are withheld from an export unless you confirm it. Nothing is sent anywhere.";

function download(name: string, data: unknown) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export default function RecordDialog({ session, onClose }: { session: Pick<SessionMeta, "id" | "title" | "recordForTests">; onClose: () => void }) {
  const on = !!session.recordForTests;
  const [ownerText, setOwnerText] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const exportNow = async () => {
    setBusy(true);
    setError("");
    setSaved("");
    try {
      const rec = await getRecording(session.id, ownerText);
      const name = `recording-${session.id.slice(0, 8)}.json`;
      download(name, rec);
      setSaved(name);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog title="Record for tests" onClose={onClose}>
      <div className="record" data-testid="record-for-tests">
        <p className="record-stored">{STORED}</p>
        <p className="record-state" role="status">
          Recording is {on ? "on" : "off"} for this conversation.
        </p>
        <div className="record-row">
          <button type="button" onClick={() => void setRecording(session.id, !on)}>
            {on ? "Stop recording" : "Start recording"}
          </button>
        </div>
        <div className="record-export">
          <label className="record-check">
            <input type="checkbox" checked={ownerText} onChange={(e) => setOwnerText(e.target.checked)} />
            <span>Include my own words in the export (what I typed or said)</span>
          </label>
          <button type="button" disabled={busy} onClick={() => void exportNow()}>
            Export
          </button>
        </div>
        {error && (
          <div className="record-error" role="alert">
            {error}
          </div>
        )}
        {saved && <div className="record-saved">Saved as {saved}.</div>}
      </div>
    </Dialog>
  );
}
