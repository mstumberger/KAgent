// "Edit tags" of a model (models.md section 14.0): two boxes, "Shown" and "Not shown", with the tags as chips that are dragged from one to
// the other or moved with their button. A tag changes nothing but what is shown and searched. Nothing is saved before Save.
import { useId, useState, type DragEvent, type FormEvent } from "react";
import { api, type ModelRow, type ProviderView } from "../../../api";
import Dialog from "../../dialog";
import { bareId, warnsTag } from "./present";
import { bodyOf, cleanTag, draftOfTags, moveTag, TAG_RULE, type TagsDraft } from "./tagsDraft";
import "./tags-dialog.css";

const DRAG_TYPE = "application/x-kagent-tag";
type Side = "shown" | "hidden";

export default function TagsDialog({ p, model, known, onClose, onSaved }: { p: ProviderView; model: ModelRow; known: string[]; onClose: () => void; onSaved: () => void }) {
  const [draft, setDraft] = useState<TagsDraft>(() => draftOfTags(model, known));
  const [typed, setTyped] = useState("");
  const [over, setOver] = useState<Side | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const errId = useId();

  const move = (tag: string, to: Side) => {
    const next = moveTag(draft, tag, to);
    setError(next.error ?? "");
    if (!next.error) setDraft(next.draft);
  };
  const add = (e: FormEvent) => {
    e.preventDefault();
    const tag = cleanTag(typed);
    if (!tag) {
      setError(TAG_RULE);
      return;
    }
    move(tag, "shown");
    setTyped("");
  };
  const save = async () => {
    setSaving(true);
    try {
      await api.put(`/api/providers/${p.id}`, { models: [{ id: model.id, ...bodyOf(draft) }] });
      onSaved();
    } catch (e) {
      setError(`Not saved: ${e instanceof Error ? e.message : String(e)}`);
      setSaving(false);
    }
  };

  const box = (side: Side, title: string, hint: string) => (
    <section
      className={`tg-box${over === side ? " over" : ""}`}
      aria-label={title}
      data-tags={side}
      onDragOver={(e: DragEvent<HTMLElement>) => {
        if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        if (over !== side) setOver(side);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(null);
      }}
      onDrop={(e) => {
        e.preventDefault();
        setOver(null);
        const tag = e.dataTransfer.getData(DRAG_TYPE);
        if (tag) move(tag, side);
      }}
    >
      <h4>{title}</h4>
      <p className="hint">{hint}</p>
      <ul>
        {draft[side].map((tag) => {
          const from = draft.auto.includes(tag) ? "KAgent read it from the model" : draft.listed.includes(tag) ? "The server's list gives it" : "Your own tag";
          return (
            <li
              key={tag}
              className={`tg-chip${warnsTag(tag) ? " warns" : ""}`}
              title={from}
              draggable
              onDragStart={(e) => {
                e.dataTransfer.setData(DRAG_TYPE, tag);
                e.dataTransfer.effectAllowed = "move";
              }}
              onDragEnd={() => setOver(null)}
            >
              <span>{tag}</span>
              <button type="button" aria-label={side === "shown" ? `Take ${tag} off` : `Show ${tag}`} onClick={() => move(tag, side === "shown" ? "hidden" : "shown")}>
                {side === "shown" ? "×" : "+"}
              </button>
            </li>
          );
        })}
        {draft[side].length === 0 && <li className="hint tg-none">{side === "shown" ? "No tags: drag one here" : "Nothing here"}</li>}
      </ul>
    </section>
  );

  return (
    <Dialog
      title={`Tags of ${bareId(model.id)}`}
      wide
      onClose={onClose}
      footer={
        <>
          <span className="spacer" />
          <button type="button" disabled={saving} onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="primary" disabled={saving} onClick={() => void save()}>
            Save
          </button>
        </>
      }
    >
      <p className="hint">Tags help you find a model. They change nothing about what it does or may be used for.</p>
      <div className="tg-boxes">
        {box("shown", "Shown", "Beside the model's name, and found by the search.")}
        {box("hidden", "Not shown", "Tags you took off, and tags your other models have.")}
      </div>
      <form className="tg-add" onSubmit={add}>
        <input type="text" aria-label="New tag" placeholder="New tag" maxLength={40} value={typed} aria-describedby={error ? errId : undefined} onChange={(e) => setTyped(e.target.value)} />
        <button type="submit" disabled={typed.trim() === ""}>
          Add
        </button>
      </form>
      {error && (
        <p className="ui-inline-bad" role="alert" id={errId}>
          {error}
        </p>
      )}
    </Dialog>
  );
}
