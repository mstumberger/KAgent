// The models folder card (models-folder.md section 9): the folder in use, whether it is the default or the owner's choice, its state in
// plain words, Change (a text field and a confirm that names what stops) and, when the folder is not the pinned one, "Use the folder
// that is there now". Everything the daemon says (paths, sentences) is shown as plain text.
import { useCallback, useEffect, useState } from "react";
import { Badge, Confirm, GroupCard, Row, type BadgeTone } from "../ui";
import { size } from "./api";
import { folderApi, type FolderState, type FolderView } from "./folder-api";
import MoveCard from "./MoveCard";

/** What each state means for the owner and what they can do (models-folder.md section 9). */
export const STATE: Record<FolderState, { label: string; tone: BadgeTone; what: string }> = {
  ready: { label: "Ready", tone: "ok", what: "KAgent loads, downloads and keeps models only in this folder." },
  missing: {
    label: "Not available",
    tone: "bad",
    what: "Nothing is at this path. If it is on another disk, mount the disk, then press Check again. Until then no model is loaded and nothing is downloaded.",
  },
  changed: {
    label: "Not the folder you chose",
    tone: "bad",
    what: "Something else is at this path now: another disk, or an empty folder where the disk should be. If the right disk is mounted, press Check again. If this really is the folder to use, press Use the folder that is there now. Until then no model is loaded and nothing is downloaded.",
  },
  unsafe: {
    label: "Not usable",
    tone: "bad",
    what: "The folder does not pass KAgent's safety check (the sentence below says why, and for permissions which chmod fixes it). Fix it, or choose another folder. Until then no model is loaded and nothing is downloaded.",
  },
};

/** The only client-side check: an absolute path, or one that starts with ~/. The daemon decides everything else. */
export const absolute = (p: string) => p.startsWith("/") || p.startsWith("~/");

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function FolderCard({ isDefault, tick, onChanged }: { isDefault: boolean | null; tick: unknown; onChanged: () => void }) {
  const [view, setView] = useState<FolderView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<"change" | "repin" | null>(null);

  const load = useCallback(() => {
    folderApi
      .state()
      .then((v) => {
        setView(v);
        setError(null);
      })
      .catch((e) => setError(reason(e)));
  }, []);

  useEffect(() => {
    load();
  }, [load, tick]);

  const act = (what: () => Promise<FolderView>) => {
    setBusy(true);
    setError(null);
    what()
      .then((v) => {
        setView(v);
        setPath("");
        onChanged();
      })
      .catch((e) => setError(reason(e)))
      .finally(() => setBusy(false));
  };

  const st = view ? STATE[view.state] : null;
  const typed = path.trim();
  const canSave = !busy && typed !== "" && absolute(typed) && typed !== view?.path;
  return (
    <GroupCard title="Models folder" description="One folder holds every model KAgent loads, downloads or keeps. Nothing is loaded from anywhere else, and when the folder is not there nothing is loaded and nothing is downloaded.">
      {error && !view && (
        <p className="lm-error" role="alert">
          {error}
        </p>
      )}
      {view && st && (
        <div className="lm-folder" data-state={view.state} data-default={isDefault === null ? undefined : String(isDefault)}>
          <Row label="Folder in use" hint={isDefault === null ? undefined : isDefault ? "The default, in your home folder." : "The folder you chose."} stacked>
            <p className="lm-path" aria-label="Folder in use">
              <code>{view.path}</code>
            </p>
            <p className="lm-folder-state">
              <Badge tone={st.tone}>{st.label}</Badge> {view.freeMb != null && view.state === "ready" && <span className="hint">{size(view.freeMb)} free on its disk.</span>}
            </p>
            <p className="hint lm-folder-what">{st.what}</p>
            {view.message && (
              <p className={view.state === "ready" ? "hint" : "lm-error"} role={view.state === "ready" ? undefined : "alert"} data-folder-message>
                {view.message}
              </p>
            )}
            {view.state !== "ready" && (
              <div className="lm-actions">
                <button type="button" disabled={busy} onClick={load}>
                  Check again
                </button>
                {view.state === "changed" && (
                  <button type="button" disabled={busy} onClick={() => setConfirm("repin")}>
                    Use the folder that is there now
                  </button>
                )}
              </div>
            )}
          </Row>
          <Row label="Change folder" hint="A folder that exists, as a full path (or starting with ~/). KAgent never makes it: a disk that is not mounted would get the folder on the wrong disk." stacked>
            <div className="lm-dir">
              <input type="text" aria-label="New models folder" placeholder="/path/to/models" value={path} onChange={(e) => setPath(e.target.value)} />
              <button type="button" disabled={!canSave} onClick={() => setConfirm("change")}>
                Save folder
              </button>
            </div>
            {typed !== "" && !absolute(typed) && <p className="hint">Use a full path: it starts with / or ~/.</p>}
          </Row>
        </div>
      )}
      {error && view && (
        <p className="lm-error" role="alert" data-folder-error>
          {error}
        </p>
      )}
      {view && <MoveCard ready={view.state === "ready"} tick={tick} onDone={onChanged} />}
      {confirm === "change" && (
        <Confirm
          title="Use this folder for models?"
          body={`KAgent will load, download and keep models only in ${typed}. The llama.cpp router stops and starts again from the new folder. Models in the old folder are not used until you move them.`}
          confirmLabel="Use this folder"
          onConfirm={() => {
            setConfirm(null);
            act(() => folderApi.change(typed));
          }}
          onCancel={() => setConfirm(null)}
        />
      )}
      {confirm === "repin" && view && (
        <Confirm
          title="Use the folder that is there now?"
          body={`${view.path} is not the folder KAgent remembered (another disk or another folder is there now). KAgent will treat what is there now as the models folder. The llama.cpp router stops and starts again.`}
          confirmLabel="Use it"
          onConfirm={() => {
            setConfirm(null);
            act(() => folderApi.repin());
          }}
          onCancel={() => setConfirm(null)}
        />
      )}
    </GroupCard>
  );
}
