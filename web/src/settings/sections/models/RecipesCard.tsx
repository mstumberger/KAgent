// Recipes (docs/specs/media.md section 8.5): named ways to make pictures and speech, kept as skills. List, run, edit, delete. A recipe of
// another source (imported, bundled) is changed on the Skills page, and an imported one runs only after it is switched on there.
import { useEffect, useState } from "react";
import { mediaApi, type RecipeRow } from "../../../mediaApi";
import { prefillComposer, useStore } from "../../../store";
import { Badge, Confirm, GroupCard } from "../../ui";
import { useSettingPatch } from "../../useSettingPatch";
import RecipeDialog, { emptyRecipe } from "./RecipeDialog";
import "./recipe-dialog.css";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function RecipesCard() {
  const tick = useStore().skillsTick;
  const { report } = useSettingPatch();
  const [rows, setRows] = useState<RecipeRow[]>([]);
  const [round, setRound] = useState(0);
  const [dialog, setDialog] = useState<{ edit?: RecipeRow } | null>(null);
  const [removing, setRemoving] = useState<RecipeRow | null>(null);

  useEffect(() => {
    void mediaApi.recipes().then(setRows, () => setRows([]));
  }, [tick, round]);
  const reload = () => setRound((n) => n + 1);

  const run = (r: RecipeRow) => prefillComposer(`/${r.name} `).catch((e: unknown) => report(`The chat could not be opened: ${why(e)}`, true));

  return (
    <GroupCard title="Recipes" description="A recipe is a skill that makes one kind of media the same way each time: the model, the settings and a prompt with variables. Run it with /name in the chat; it asks and counts against the budget like any call.">
      <div className="row">
        <button type="button" onClick={() => setDialog({})}>
          New recipe
        </button>
      </div>
      <div className="rc-list" aria-label="Recipes">
        {rows.length === 0 && <span className="hint">No recipe yet. Make a picture, then use Save as recipe on its card, or start from New recipe.</span>}
        {rows.map((r) => (
          <div className="rc-item" key={r.name} data-recipe={r.name}>
            <div className="rc-head">
              <span className="rc-name">{r.name}</span>
              <Badge tone="neutral">{r.recipe?.tool === "create_audio" ? "speech" : r.recipe ? "picture" : "not readable"}</Badge>
              <Badge tone={r.source === "user" ? "accent" : "neutral"}>{r.source === "user" ? "mine" : r.source}</Badge>
              {!r.enabled && <Badge tone="warn">off</Badge>}
              <span className="rc-actions">
                <button type="button" disabled={!r.recipe || !r.enabled || r.shadowed} aria-label={`Run ${r.name}`} title={r.enabled ? "Open the chat with /" + r.name : "Switch it on in Settings -> Skills first"} onClick={() => void run(r)}>
                  Run
                </button>
                <button type="button" disabled={r.source !== "user" || !r.recipe} aria-label={`Edit ${r.name}`} title={r.source === "user" ? "" : "Change it on the Skills page"} onClick={() => setDialog({ edit: r })}>
                  Edit
                </button>
                <button type="button" disabled={r.source !== "user"} aria-label={`Delete ${r.name}`} onClick={() => setRemoving(r)}>
                  Delete
                </button>
              </span>
            </div>
            {r.description && <span className="hint">{r.description}</span>}
            {r.recipe && <span className="rc-template">{r.recipe.template}</span>}
            {r.recipe && r.recipe.variables.length > 0 && <span className="hint">Variables: {r.recipe.variables.map((v) => v.name + (v.required ? "*" : "")).join(", ")}</span>}
            {r.problem && <span className="ui-inline-bad">{r.problem}</span>}
          </div>
        ))}
      </div>
      {dialog && (
        <RecipeDialog
          editing={dialog.edit?.name}
          initialName={dialog.edit?.name}
          initialDescription={dialog.edit?.description}
          initial={dialog.edit?.recipe ?? emptyRecipe()}
          onClose={() => setDialog(null)}
          onSaved={() => {
            setDialog(null);
            reload();
          }}
        />
      )}
      {removing && (
        <Confirm
          title={`Delete ${removing.name}?`}
          body="The recipe and its skill are removed. Nothing that was made with it is touched."
          confirmLabel="Delete"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const name = removing.name;
            setRemoving(null);
            void mediaApi.remove(name).then(reload, (e: unknown) => report(`Not deleted: ${why(e)}`, true));
          }}
        />
      )}
    </GroupCard>
  );
}
