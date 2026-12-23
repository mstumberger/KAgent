// The tree of the topic memories (ui-settings.md section 25): folders with a count each, "Needs review (n)" pinned on top, the
// memories of the open folder under it. One component for Settings -> Memory and for a project's folder on Settings -> Projects.
// It holds no data of its own: the page gives it the memories it shows (search and type filter already applied) and the folder picked.
import type { MemoryView } from "./client";
import { TYPE_LABEL, folderRows, inFolder, isCandidate, needsReview, projectName, sortMemories, state } from "./shared";
import { ago } from "../skills/shared";
import { Badge } from "../ui";

interface Props {
  memories: MemoryView[];
  /** The key of the folder picked: `review`, `all`, a type folder or `projects/<leaf>`. */
  folder: string;
  onFolder: (key: string) => void;
  /** The name of the memory open on the right. */
  selected: string | null;
  onOpen: (m: MemoryView) => void;
  /** The core files, listed under the folder `core`; opening one goes to its editor. */
  core?: MemoryView[];
  onCore?: (m: MemoryView) => void;
  /** Words for an empty tree. */
  empty?: string;
}

export default function MemoryTree({ memories, folder, onFolder, selected, onOpen, core = [], onCore, empty }: Props) {
  const rows = folderRows(memories, core.length);
  // A folder the list no longer holds (the last memory in it was deleted) falls back to all of them.
  const at = rows.some((r) => r.key === folder) ? folder : "all";
  const sorted = sortMemories(memories);
  // Under All the memories sit in their own folders; a folder picked shows its own; Needs review lists the ones that wait.
  const under = (key: string) =>
    key === "all" || key === "core" ? [] : key === "review" ? (at === "review" ? sorted.filter((m) => inFolder(m, "review")) : []) : at === "all" || at === key ? sorted.filter((m) => inFolder(m, key)) : [];
  return (
    <div className="mem-tree" data-testid="memory-tree" data-folder={at}>
      {rows.map((r) => {
        const open = r.key === at || (at === "all" && r.key !== "review" && r.key !== "all");
        return (
          <div key={r.key} className={`mem-folder${open ? " open" : ""}`} data-folder={r.key}>
            <button type="button" className={`pv-nav-item mem-folder-row${open ? " active" : ""}`} aria-pressed={open} onClick={() => onFolder(r.key)}>
              <span className="mem-folder-name">{r.label}</span>
              <span className={`mem-count${r.key === "review" && r.count ? " warn" : ""}`} data-testid={`mem-count-${r.key}`}>
                {r.count}
              </span>
            </button>
            {open && r.key === "core" && core.map((m) => (
              <button key={m.name} type="button" className="pv-nav-item mem-row mem-leaf" data-memory={m.name} onClick={() => onCore?.(m)}>
                <span className="mem-name"><span className="mem-n">{m.name}</span></span>
                <span className="mem-desc">{m.description || "core file"}</span>
              </button>
            ))}
            {under(r.key).map((m) => <Leaf key={m.name} m={m} at={selected === m.name} onOpen={onOpen} />)}
          </div>
        );
      })}
      {memories.length === 0 && <div className="hint pv-nav-empty">{empty ?? "Nothing matches"}</div>}
    </div>
  );
}

function Leaf({ m, at, onOpen }: { m: MemoryView; at: boolean; onOpen: (m: MemoryView) => void }) {
  const gone = state(m);
  const updated = ago(m.updatedAt);
  return (
    <button
      type="button"
      className={`pv-nav-item mem-row mem-leaf${at ? " active" : ""}${gone ? " retired" : ""}`}
      data-memory={m.name}
      aria-current={at ? "page" : undefined}
      title={m.description}
      onClick={() => onOpen(m)}
    >
      <span className="mem-name">
        <span className="mem-n">{m.name}</span>
        <Badge tone="neutral">{TYPE_LABEL[m.type]}</Badge>
        {m.source === "agent" && <Badge tone="accent">agent</Badge>}
        {m.source === "capture" && <Badge tone="accent">browser</Badge>}
        {m.origin && <Badge tone="accent">imported</Badge>}
        {isCandidate(m) ? <Badge tone="warn">not accepted</Badge> : needsReview(m) && <Badge tone="warn">not reviewed</Badge>}
        {gone && <Badge tone="neutral">{gone}</Badge>}
        {m.project && <Badge tone="neutral">{projectName(m.project)}</Badge>}
        {m.notEmbedded && <Badge tone="warn">not embedded</Badge>}
      </span>
      <span className="mem-desc">{m.description || "no description"}</span>
      <span className="mem-meta">updated {updated || m.updatedAt}</span>
    </button>
  );
}
