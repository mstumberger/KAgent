// A recipe (docs/specs/media.md section 8.5): the tool, its settings, the prompt template with its variables. It is saved as a skill of
// the owner (skills.md section 12), so it is also on the Skills page. Used from the Recipes card (new, edit) and from a made picture or
// speech in the chat ("Save as recipe").
import { useId, useState, type FormEvent } from "react";
import { mediaApi, type Recipe, type RecipeVariable } from "../../../mediaApi";
import Dialog from "../../dialog";
import "./recipe-dialog.css";
import Select from "../../Select";

export const SIZES = ["256x256", "512x512", "1024x1024", "1024x1536", "1536x1024", "1792x1024", "1024x1792"];
const NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;
const VAR = /^[a-z][a-z0-9_]{0,31}$/;

export const emptyRecipe = (tool: Recipe["tool"] = "create_image"): Recipe => ({ tool, model: "", settings: {}, template: "", variables: [] });

/** A made picture's or speech's prompt as the template of a recipe with no variables: a `{{` or `}}` in it would be a place, so it is softened. */
export function recipeFrom(tool: Recipe["tool"], prompt: string, size?: string): Recipe {
  const template = prompt.replace(/\{\{/g, "{").replace(/\}\}/g, "}").slice(0, 4000);
  return { ...emptyRecipe(tool), template, settings: tool === "create_image" && size && SIZES.includes(size) ? { size } : {} };
}

interface Props {
  /** The name of the recipe being edited; none: a new one. */
  editing?: string;
  initialName?: string;
  initialDescription?: string;
  initial: Recipe;
  onClose: () => void;
  onSaved: () => void;
}

export default function RecipeDialog({ editing, initialName = "", initialDescription = "", initial, onClose, onSaved }: Props) {
  const formId = useId();
  const [name, setName] = useState(initialName);
  const [description, setDescription] = useState(initialDescription);
  const [r, setR] = useState<Recipe>(initial);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const image = r.tool === "create_image";
  const setVar = (i: number, patch: Partial<RecipeVariable>) => setR({ ...r, variables: r.variables.map((v, j) => (j === i ? { ...v, ...patch } : v)) });

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!editing && !NAME.test(name.trim())) return setError("A name is lowercase letters, digits and hyphens, like flat-icon.");
    if (r.template.trim() === "") return setError("Write the prompt: what the recipe makes.");
    const bad = r.variables.find((v) => !VAR.test(v.name));
    if (bad) return setError(`Variable '${bad.name}': a name is lowercase letters, digits and _, starting with a letter.`);
    const recipe: Recipe = { ...r, model: image ? r.model.trim() : "", settings: image ? { ...(r.settings.size ? { size: r.settings.size } : {}), ...(r.settings.n ? { n: r.settings.n } : {}) } : { ...(r.settings.voice?.trim() ? { voice: r.settings.voice.trim() } : {}) } };
    setSaving(true);
    try {
      if (editing) await mediaApi.update(editing, description, recipe);
      else await mediaApi.create(name.trim(), description, recipe);
      onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      title={editing ? `Edit recipe ${editing}` : "New recipe"}
      wide
      onClose={onClose}
      footer={
        <>
          {error && (
            <span className="ui-inline-bad" role="alert">
              {error}
            </span>
          )}
          <span className="spacer" />
          <button type="button" disabled={saving} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" form={formId} className="primary" disabled={saving}>
            Save
          </button>
        </>
      }
    >
      <form id={formId} className="rd-form" onSubmit={(e) => void save(e)}>
        {!editing && (
          <label className="rd-field">
            <span className="md-label">Name</span>
            <input type="text" aria-label="Recipe name" value={name} onChange={(e) => setName(e.target.value)} placeholder="flat-icon" />
          </label>
        )}
        <label className="rd-field">
          <span className="md-label">What it is for</span>
          <input type="text" aria-label="Recipe description" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="A flat icon for a project" />
        </label>
        <div className="rd-row">
          <label className="rd-field">
            <span className="md-label">Makes</span>
            <Select aria-label="Recipe tool" value={r.tool} disabled={!!editing} onChange={(e) => setR({ ...emptyRecipe(e.target.value as Recipe["tool"]), template: r.template, variables: r.variables })}>
              <option value="create_image">a picture (create_image)</option>
              <option value="create_audio">speech (create_audio)</option>
            </Select>
          </label>
          {image ? (
            <>
              <label className="rd-field">
                <span className="md-label">Size</span>
                <Select aria-label="Recipe size" value={r.settings.size ?? ""} onChange={(e) => setR({ ...r, settings: { ...r.settings, size: e.target.value || undefined } })}>
                  <option value="">the provider&apos;s default</option>
                  {SIZES.map((s) => (
                    <option key={s}>{s}</option>
                  ))}
                </Select>
              </label>
              <label className="rd-field">
                <span className="md-label">How many</span>
                <Select aria-label="Recipe count" value={String(r.settings.n ?? 1)} onChange={(e) => setR({ ...r, settings: { ...r.settings, n: Number(e.target.value) } })}>
                  {[1, 2, 3, 4].map((n) => (
                    <option key={n}>{n}</option>
                  ))}
                </Select>
              </label>
              <label className="rd-field">
                <span className="md-label">Model</span>
                <input type="text" aria-label="Recipe model" value={r.model} onChange={(e) => setR({ ...r, model: e.target.value })} placeholder="the Image model of Defaults" />
              </label>
            </>
          ) : (
            <label className="rd-field">
              <span className="md-label">Voice</span>
              <input type="text" aria-label="Recipe voice" value={r.settings.voice ?? ""} onChange={(e) => setR({ ...r, settings: { voice: e.target.value } })} placeholder="the voice that is set" />
            </label>
          )}
        </div>
        <label className="rd-field">
          <span className="md-label">Prompt</span>
          <textarea aria-label="Recipe prompt" spellCheck={false} value={r.template} onChange={(e) => setR({ ...r, template: e.target.value })} placeholder="A flat icon of {{subject}}, plain background, no text" />
          <span className="hint">Put {"{{name}}"} where a variable goes. A value is only text: it is never run, read as a file or filled again.</span>
        </label>
        <div className="rd-vars" role="group" aria-label="Variables">
          <span className="md-label">Variables</span>
          {r.variables.map((v, i) => (
            <div className="rd-var" key={i}>
              <input type="text" aria-label={`Variable ${i + 1} name`} placeholder="name" value={v.name} onChange={(e) => setVar(i, { name: e.target.value })} />
              <input type="text" aria-label={`Variable ${i + 1} description`} placeholder="what it is" value={v.description} onChange={(e) => setVar(i, { description: e.target.value })} />
              <input type="text" aria-label={`Variable ${i + 1} default`} placeholder="default" value={v.default} onChange={(e) => setVar(i, { default: e.target.value })} />
              <label className="rd-req">
                <input type="checkbox" aria-label={`Variable ${i + 1} required`} checked={v.required} onChange={(e) => setVar(i, { required: e.target.checked })} /> required
              </label>
              <button type="button" aria-label={`Remove variable ${i + 1}`} onClick={() => setR({ ...r, variables: r.variables.filter((_, j) => j !== i) })}>
                Remove
              </button>
            </div>
          ))}
          {r.variables.length < 8 && (
            <button type="button" onClick={() => setR({ ...r, variables: [...r.variables, { name: "", description: "", required: false, default: "" }] })}>
              Add a variable
            </button>
          )}
        </div>
      </form>
    </Dialog>
  );
}
