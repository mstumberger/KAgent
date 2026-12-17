// The memory folder of the picked project on Settings -> Projects (ui-settings.md section 25): the SAME tree component as Settings ->
// Memory, holding only the memories that carry this project's folder, and the same detail under it. Opening one marks it seen as there.
import { useEffect, useState } from "react";
import { events } from "../../events";
import { memoryApi, type MemoryView } from "../memory/client";
import MemoryDetail from "../memory/MemoryDetail";
import MemoryTree from "../memory/MemoryTree";
import { markSeen } from "../memory/open";
import "../memory/memory.css";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
const same = (a: string, b: string) => a.replace(/\/+$/, "") === b.replace(/\/+$/, "");

export default function ProjectMemory({ path }: { path: string }) {
  const [all, setAll] = useState<MemoryView[] | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [round, setRound] = useState(0);
  const [folder, setFolder] = useState("all");
  const [picked, setPicked] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    memoryApi
      .overview()
      .then((o) => {
        if (!live) return;
        setAll(o.memories);
        setError("");
      })
      .catch((e: unknown) => {
        if (live) setError(why(e));
      });
    return () => {
      live = false;
    };
  }, [round]);
  useEffect(() => {
    const off = events.on((ev) => {
      if (ev.type === "memoryChanged") setRound((n) => n + 1);
    });
    return () => {
      off();
    };
  }, []);

  const mine = (all ?? []).filter((m) => !!m.project && same(m.project, path));
  const selected = mine.find((m) => m.name === picked) ?? null;
  const patch = (m: MemoryView) => setAll((a) => (a ? a.map((x) => (x.name === m.name ? m : x)) : a));
  const report = (text: string) => setNote(text);
  const open = (m: MemoryView) => {
    setPicked(m.name);
    markSeen(m, patch, report);
  };

  return (
    <div className="pj-memory" data-testid="pj-memory">
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
      {all && mine.length === 0 && <p className="hint" data-testid="pj-memory-empty">No memories of this project yet. The agent saves them in its conversations; each one is shown here.</p>}
      {mine.length > 0 && (
        <div className="pj-memory-cols">
          <MemoryTree memories={mine} folder={folder} onFolder={setFolder} selected={picked} onOpen={open} />
          <div className="pj-memory-detail">
            {selected ? (
              <MemoryDetail key={selected.name} memory={selected} known={mine.map((m) => m.name)} onLink={(n) => setPicked(n)} onChanged={() => setRound((n) => n + 1)} onPatch={patch} report={report} />
            ) : (
              <p className="hint">Pick a memory to read it, change it, forget it or delete it.</p>
            )}
            {note && <p className="hint" data-testid="pj-memory-note">{note}</p>}
          </div>
        </div>
      )}
    </div>
  );
}
