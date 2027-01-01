// The models of a provider (models.md section 7.4): a row each, with what it is used
// for, its badges, Test, and a menu with Edit, Usage and Delete. A drag on the
// handle reorders the rows; "Add model" opens the dialog for a model that is new.
import { useState } from "react";
import { ApiError, api, type ModelRow, type ProviderView, type Settings, type Template } from "../../../api";
import Icon from "../../../components/Icon";
import { Badge, Confirm, Toggle } from "../../ui";
import { useDragList } from "../../dragList";
import ModelDialog from "./ModelDialog";
import ModelUsageDialog from "./ModelUsageDialog";
import NotUsed from "./NotUsed";
import RowMenu from "./RowMenu";
import { testModel, useMarks, useRunning } from "./modelTest";
import TagsDialog from "./TagsDialog";
import TestAll from "./TestAll";
import { bareId, contextLabel, decides, isNotUsed, priceLabel, rolesInUse, warnsTag, type Run } from "./present";

export default function ModelList({
  p,
  template,
  settings,
  busy,
  run,
  reload,
}: {
  p: ProviderView;
  template?: Template;
  settings?: Settings;
  busy: boolean;
  run: Run;
  reload: () => void;
}) {
  const testing = useRunning();
  const marks = useMarks();
  const [filter, setFilter] = useState("");
  const [onlyEnabled, setOnlyEnabled] = useState(p.models.length > 15);
  const [askDelete, setAskDelete] = useState<ModelRow | null>(null);
  const [notRemoved, setNotRemoved] = useState("");
  // The open dialog: a model's, or `null` for "Add model".
  const [dialog, setDialog] = useState<{ model?: ModelRow } | null>(null);
  const [menu, setMenu] = useState<{ id: string; anchor: DOMRect } | null>(null);
  // The model whose usage is shown, by id: the row is read from the list, so it is as fresh as the list.
  const [usageFor, setUsageFor] = useState<string | null>(null);
  const usageOf = p.models.find((m) => m.id === usageFor);
  const [tagsFor, setTagsFor] = useState<ModelRow | null>(null);
  const ids = p.models.map((m) => m.id);
  const matching = p.models.filter((m) => (!onlyEnabled || m.enabled) && m.id.toLowerCase().includes(filter.toLowerCase()));
  // The rows the provider's list says no job uses are a group of their own, apart from the rows with a switch.
  const shown = matching.filter((m) => !isNotUsed(m));
  const notUsed = p.models.filter((m) => isNotUsed(m) && m.id.toLowerCase().includes(filter.toLowerCase()));
  // Rows are dragged only when every row is on the page.
  const reorderable = filter === "" && matching.length === p.models.length && notUsed.length === 0;
  const drag = useDragList(
    () => ids,
    (order) => void run("Reorder models", async () => void (await api.put(`/api/providers/${p.id}`, { modelOrder: order }))),
  );

  const remove = async (m: ModelRow) => {
    try {
      await api.put(`/api/providers/${p.id}`, { removeModels: [m.id] });
      setAskDelete(null);
      reload();
    } catch (e) {
      // A 409 says which setting still names the model.
      setNotRemoved(e instanceof ApiError ? e.message : String(e));
    }
  };

  return (
    <div className="pv-models">
      <div className="pv-models-head">
        <h4>
          Models <span className="hint">{p.models.filter((m) => m.enabled && !isNotUsed(m)).length} of {p.models.filter((m) => !isNotUsed(m)).length} enabled</span>
        </h4>
        <input className="pv-search small" placeholder="Filter models" aria-label="Filter models" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <label className="check-inline">
          <input type="checkbox" checked={onlyEnabled} onChange={(e) => setOnlyEnabled(e.target.checked)} /> Enabled only
        </label>
        <TestAll p={p} busy={busy} reload={reload} />
        <button className="pv-mini" disabled={busy} onClick={() => setDialog({})}>
          <Icon name="plus" size={14} />
          Add model
        </button>
      </div>
      {p.models.length === 0 && <p className="hint">No models yet: Fetch models, or add one.</p>}
      <ul className="pv-model-list">
        {shown.map((m) => {
          const ref = `${p.id}::${m.id}`;
          const liveOnly = m.roles.length > 0 && m.roles.every((r) => r === "live");
          return (
            <li key={m.id} {...drag.row(m.id, `pv-model${m.enabled ? "" : " off"}`, reorderable)}>
              {reorderable ? (
                <button {...drag.handle(m.id, bareId(m.id))}>
                  <Icon name="handle" size={14} />
                </button>
              ) : (
                <span className="pv-grip-space" />
              )}
              <Toggle
                checked={m.enabled}
                disabled={busy}
                title={m.enabled ? "Disable model" : "Enable model"}
                onChange={(v) => void run("Model", async () => void (await api.put(`/api/providers/${p.id}`, { models: [{ id: m.id, enabled: v }] })))}
              />
              <span className="pv-model-id" title={m.id}>
                {bareId(m.id)}
              </span>
              <span className="pv-ctx">
                <Badge tone="neutral">{contextLabel(m.effective.contextWindow)}</Badge>
              </span>
              <span className="pv-marks" title={m.tags?.length ? `Tags: ${m.tags.join(", ")}` : undefined}>
                {/* A tag that warns is first: badges without room are hidden from the end. */}
                {[...(m.tags ?? [])].sort((a, b) => Number(warnsTag(b)) - Number(warnsTag(a))).map((t) => (
                  <Badge key={`tag-${t}`} tone={warnsTag(t) ? "caution" : "neutral"}>
                    {t}
                  </Badge>
                ))}
                {m.details?.kind === "embedding" && <Badge tone="neutral">embedding</Badge>}
                {decides(m) && (
                  <span title="Answers pick-one and yes-or-no questions. It never chats.">
                    <Badge tone="neutral">Decision</Badge>
                  </span>
                )}
                {m.details?.free && (
                  <Badge tone="ok">free</Badge>
                )}
                {m.locked && (
                  <span className="pv-locked" title="OpenCode's free models answer only inside OpenCode's own client. Test calls the model once with your key: if it answers, it can be used.">
                    <Badge tone="neutral">OpenCode only</Badge>
                  </span>
                )}
                {!m.details?.free && m.details?.inputPrice !== undefined && m.details?.outputPrice !== undefined && (
                  <span className="pv-price" title="USD per million tokens, input / output">
                    {priceLabel({ input: m.details.inputPrice, output: m.details.outputPrice })}
                  </span>
                )}
                {m.effective.supportsImage && (
                  <span className="pv-icon" title="Reads images">
                    <Icon name="image" size={14} />
                  </span>
                )}
                {rolesInUse(ref, settings).map((role) => (
                  <Badge key={role} tone="accent">
                    {role}
                  </Badge>
                ))}
              </span>
              <span className="spacer" />
              {marks.get(ref) && (
                <span className={`pv-mark ${marks.get(ref)?.ok ? "ok" : "bad"}`} role="img" title={marks.get(ref)?.title} aria-label={marks.get(ref)?.ok ? `Test passed: ${marks.get(ref)?.title}` : `Test failed: ${marks.get(ref)?.title}`} />
              )}
              {!liveOnly && m.details?.kind !== "embedding" && (
                <button
                  className="pv-mini pv-test"
                  disabled={busy || testing.has(ref)}
                  aria-busy={testing.has(ref)}
                  onClick={() =>
                    // Its own toast shows the result (models.md section 17): not `run`, which would hold every other button.
                    void testModel(p, m.id).then((r) => {
                      // A free model of OpenCode that answered can be used from now on (it is remembered for the model); a failure sets the card's last error.
                      if (r.unlocked || !r.ok) reload();
                    })
                  }
                >
                  {testing.has(ref) && <span className="spinner" aria-hidden="true" />}
                  Test
                </button>
              )}
              <RowMenu
                name={bareId(m.id)}
                busy={busy}
                anchor={menu?.id === m.id ? menu.anchor : null}
                onOpen={(anchor) => setMenu({ id: m.id, anchor })}
                onClose={() => setMenu(null)}
                onEdit={() => setDialog({ model: m })}
                onTags={() => setTagsFor(m)}
                onUsage={() => setUsageFor(m.id)}
                onDelete={() => {
                  setNotRemoved("");
                  setAskDelete(m);
                }}
              />
            </li>
          );
        })}
        {shown.length === 0 && notUsed.length === 0 && p.models.length > 0 && <li className="hint">No model matches.</li>}
      </ul>
      <NotUsed models={notUsed} />
      {usageOf && (
        <ModelUsageDialog
          p={p}
          model={usageOf}
          onClose={() => setUsageFor(null)}
          onSetPrice={() => {
            setUsageFor(null);
            setDialog({ model: usageOf });
          }}
        />
      )}

      {tagsFor && (
        <TagsDialog
          p={p}
          model={tagsFor}
          known={p.models.flatMap((m) => m.ownTags ?? [])}
          onClose={() => setTagsFor(null)}
          onSaved={() => {
            setTagsFor(null);
            reload();
          }}
        />
      )}
      {dialog && (
        <ModelDialog
          mode={dialog.model ? "edit" : "new"}
          model={dialog.model}
          provider={p}
          template={template}
          onClose={() => setDialog(null)}
          onSaved={() => {
            setDialog(null);
            reload();
          }}
        />
      )}
      {askDelete && (
        <Confirm
          title={`Remove ${bareId(askDelete.id)}?`}
          body={`The model is removed from ${p.name}. Its settings go with it.${notRemoved ? ` Not removed: ${notRemoved}` : ""}`}
          confirmLabel="Remove"
          danger
          onCancel={() => setAskDelete(null)}
          onConfirm={() => void remove(askDelete)}
        />
      )}
    </div>
  );
}
