// The model dialog (models.md section 7.5): the Smart switch, the model's id, its
// context window and output limit; under "Advanced settings" what it reads, its jobs,
// its reasoning levels and their mapping. With Smart on a field is empty unless the
// owner overrode it, and the placeholder is the built-in value.
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import "./model-dialog.css";
import { api, type ModelRow, type ProviderView, type Template } from "../../../api";
import Dialog from "../../dialog";
import { Toggle } from "../../ui";
import LevelsEditor from "./LevelsEditor";
import TokenPriceBlock from "./TokenPriceBlock";
import { draftOf, emptyDraft, kindOf, levelsOf, planSave, setSmart, toggleOf, type DraftError, type Field, type ModelDraft } from "./modelDraft";
import { MEDIA, type Medium } from "../../../api";
import Dropdown from "../../Dropdown";
import { apiFormatOptions, rolesFromId } from "./present";
import { API_FORMATS } from "./shared";

// The fields under the block that opens by itself when one of them is wrong.
const ADVANCED: Field[] = ["reasoningLevels", "reasoningPatches"];

export default function ModelDialog({
  mode,
  model,
  provider,
  template,
  onClose,
  onSaved,
}: {
  mode: "edit" | "new";
  /** Left out for "Add model". */
  model?: ModelRow;
  provider: ProviderView;
  template?: Template;
  onClose: () => void;
  onSaved: () => void;
}) {
  const isNew = mode === "new" || !model;
  // What the rules give the model. A model that is not saved yet has no such values.
  const inherited = model ? model.inherited : null;
  const [initial] = useState<ModelDraft>(() => (model ? draftOf(model) : emptyDraft()));
  const [draft, setDraft] = useState<ModelDraft>(initial);
  const [advanced, setAdvanced] = useState(false);
  const [error, setError] = useState<DraftError | null>(null);
  const [refused, setRefused] = useState("");
  const [saving, setSaving] = useState(false);
  const form = useRef<HTMLFormElement>(null);
  const formId = useId();
  const advancedId = useId();
  const errId = useId();
  // The roles of a new model follow its id until the owner chooses them.
  const rolesChosen = useRef(false);

  const update = (next: ModelDraft) => {
    setDraft(next);
    setError(null);
    setRefused("");
  };
  // A wrong field gets the focus.
  useEffect(() => {
    if (!error) return;
    form.current?.querySelector<HTMLElement>(`[data-field="${error.field}"]`)?.focus();
  }, [error]);

  const save = async (e?: FormEvent) => {
    e?.preventDefault();
    const plan = planSave(draft, { model, ids: provider.models.map((m) => m.id), inherited, initial, rolesTouched: rolesChosen.current });
    if (plan.error) {
      if (ADVANCED.includes(plan.error.field)) setAdvanced(true);
      setError(plan.error);
      return;
    }
    setSaving(true);
    try {
      await api.put(`/api/providers/${provider.id}`, plan.body);
      onSaved();
    } catch (e) {
      setRefused(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  };

  const wrong = (field: Field) => (error?.field === field ? error.message : "");
  const described = (field: Field) => (wrong(field) ? { "aria-invalid": true, "aria-describedby": `${errId}-${field}` } : {});
  const message = (field: Field) => (wrong(field) ? <span className="ui-inline-bad" id={`${errId}-${field}`}>{wrong(field)}</span> : null);
  const override = (on: boolean) => (on && draft.smart ? <span className="md-tag">override</span> : null);
  const idReadOnly = !isNew && !!template && [...template.models, ...template.liveModels].includes(model.id);
  const fromList = (side: "input" | "output") => (model?.capabilitiesFrom?.[side] === "list" ? <span className="md-tag" title="The provider's own model list says it">from the provider&apos;s list</span> : null);
  const setLevels = (levels: string[]) => update(levelsOf(draft, levels, inherited));
  /** A number of the basic block: empty means inherit (Smart on). */
  const numberField = (field: "contextWindow" | "maxOutputTokens", label: string, text: string, built: number | undefined) => (
    <div className="md-field-wrap">
      <label className={`md-field${text.trim() && draft.smart ? " md-override" : ""}`}>
        <span className="md-label">{label}</span>
        <span className="md-input">
          <input type="text" inputMode="numeric" data-field={field} placeholder={draft.smart ? (built !== undefined ? String(built) : "inherit") : undefined} value={text} onChange={(e) => update({ ...draft, [field]: e.target.value })} {...described(field)} />
          {override(text.trim() !== "")}
        </span>
      </label>
      {message(field)}
    </div>
  );

  return (
    <Dialog
      title={isNew ? "Add model" : "Edit model"}
      wide
      onClose={onClose}
      footer={
        <>
          <button
            type="button"
            disabled={saving}
            onClick={() => {
              setDraft(initial);
              setError(null);
              setRefused("");
            }}
          >
            Reset
          </button>
          <span className="spacer" />
          {refused && (
            <span className="ui-inline-bad" role="alert">
              Not saved: {refused}
            </span>
          )}
          <button type="button" disabled={saving} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" form={formId} className="primary" disabled={saving}>
            Save
          </button>
        </>
      }
    >
      <form ref={form} id={formId} className="md-form" onSubmit={(e) => void save(e)}>
        <div className="md-smart">
          <Toggle label="Smart configuration" checked={draft.smart} onChange={(v) => update(setSmart(draft, v, inherited))} />
          <span className="hint">Take the built-in values; only what you change here is saved.</span>
        </div>

        <div className="md-field-wrap">
          <label className="md-field">
            <span className="md-label">Model ID</span>
            <span className="md-input">
              <input
                data-field="id"
                autoFocus={isNew}
                readOnly={idReadOnly}
                title={idReadOnly ? "The id the provider's template lists (read only)" : undefined}
                placeholder={isNew ? "The id the provider's API takes" : undefined}
                value={draft.id}
                onChange={(e) => {
                  const id = e.target.value;
                  update(rolesChosen.current || !isNew ? { ...draft, id } : { ...draft, id, roles: rolesFromId(id) });
                }}
                {...described("id")}
              />
            </span>
          </label>
          {message("id")}
        </div>
        {numberField("contextWindow", "Context window", draft.contextWindow, inherited?.contextWindow)}
        {numberField("maxOutputTokens", "Max output tokens", draft.maxOutputTokens, inherited?.maxOutputTokens)}

        <div className="md-block md-caps">
          <span className="md-label">Accepts {fromList("input")}</span>
          <div className="md-toggles" role="group" aria-label="Accepts">
            {MEDIA.map((kind: Medium) => (
              <div className="md-toggle" key={kind}>
                {kind === "image" ? (
                  <Toggle label="image" checked={draft.supportsImage} onChange={() => update(toggleOf(draft, "supportsImage", inherited))} />
                ) : (
                  <Toggle label={kind} checked={draft.capInput.includes(kind)} onChange={() => update(kindOf(draft, "capInput", kind))} />
                )}
              </div>
            ))}
          </div>
          <span className="md-label">Makes {fromList("output")}</span>
          <div className="md-toggles" role="group" aria-label="Makes">
            {MEDIA.map((kind: Medium) => (
              <div className="md-toggle" key={kind}>
                <Toggle label={kind} checked={draft.capOutput.includes(kind)} onChange={() => update(kindOf(draft, "capOutput", kind))} />
              </div>
            ))}
          </div>
          <span className="hint">What the model takes in and gives back. A model that makes images can be the Image model in Defaults; one that makes text and takes text answers chat.</span>
        </div>

        {draft.capOutput.includes("image") && (
          <div className="md-block md-price" role="group" aria-label="Price" data-field="price" tabIndex={-1} {...described("price")}>
            <span className="md-label">Price of a picture {model?.details?.imagePrice != null && !draft.price.amount ? <span className="md-tag" title="The provider's own list says it">{`list: ${model.details.imagePrice} USD per image`}</span> : null}</span>
            <div className="md-price-row">
              <Dropdown id={`${formId}-price-unit`} ariaLabel="Price per" value={draft.price.unit} options={[{ value: "image", label: "per image" }, { value: "megapixel", label: "per megapixel" }]} onChange={(unit) => update({ ...draft, price: { ...draft.price, unit: unit === "megapixel" ? "megapixel" : "image" } })} />
              <input type="text" inputMode="decimal" aria-label="Price amount" placeholder="price unknown" value={draft.price.amount} onChange={(e) => update({ ...draft, price: { ...draft.price, amount: e.target.value } })} />
              <input type="text" aria-label="Price currency" className="md-currency" maxLength={3} value={draft.price.currency} onChange={(e) => update({ ...draft, price: { ...draft.price, currency: e.target.value.toUpperCase() } })} />
            </div>
            <span className="hint">What you pay per call. Empty: the price is unknown and a media budget refuses the call; the provider&apos;s list is used while it gives one. Never prefilled: type the price from your provider&apos;s page.</span>
            {message("price")}
          </div>
        )}

        <TokenPriceBlock draft={draft} model={model} update={update} described={described("tokenPrice")} message={message("tokenPrice")} />

        <div className="md-advanced">
          <button type="button" className="md-advanced-toggle" aria-expanded={advanced} aria-controls={advancedId} onClick={() => setAdvanced(!advanced)}>
            <svg className={`md-chevron${advanced ? " open" : ""}`} width={14} height={14} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M9 6l6 6-6 6" />
            </svg>
            Advanced settings
          </button>
          {advanced && (
            <div className="md-advanced-body" id={advancedId}>
              <div className="md-toggles">
                <div className="md-toggle">
                  <Toggle label="Accepts images" checked={draft.supportsImage} onChange={() => update(toggleOf(draft, "supportsImage", inherited))} />
                  {override(draft.held.includes("supportsImage"))}
                </div>
                <div className="md-toggle">
                  <Toggle label="Supports tool calls" checked={draft.supportsToolCall} onChange={() => update(toggleOf(draft, "supportsToolCall", inherited))} />
                  {override(draft.held.includes("supportsToolCall"))}
                </div>
                <div className="md-toggle">
                  <Toggle label="Answers to a JSON schema" checked={draft.supportsJsonSchema} onChange={() => update(toggleOf(draft, "supportsJsonSchema", inherited))} />
                  {override(draft.held.includes("supportsJsonSchema"))}
                </div>
              </div>

              <div className="md-block" role="group" aria-label="API type">
                <span className="md-label" id={`${formId}-api`}>API type</span>
                <Dropdown
                  id={`${formId}-api-value`}
                  ariaLabel="API type"
                  value={draft.apiType}
                  options={[{ value: "", label: `Provider's default (${API_FORMATS[provider.api.type] ?? provider.api.type})` }, ...apiFormatOptions()]}
                  onChange={(apiType) => update({ ...draft, apiType })}
                />
                <span className="hint">The API this model is called through. Leave it at the provider's default unless the provider serves this model on another one.</span>
              </div>

              {model?.details?.kind === "decision" ? (
                <span className="hint">A decision model answers typed questions and never chats: it has no chat or live role.</span>
              ) : (
                <div className="md-block" role="group" aria-label="Roles">
                  <span className="md-label">Roles</span>
                  <div className="chips">
                    {["chat", "live"].map((role) => (
                      <label key={role} className={`chip${draft.roles.includes(role) ? " on" : ""}`}>
                        <input
                          type="checkbox"
                          checked={draft.roles.includes(role)}
                          onChange={() => {
                            rolesChosen.current = true;
                            update({ ...draft, roles: draft.roles.includes(role) ? draft.roles.filter((r) => r !== role) : [...draft.roles, role] });
                          }}
                        />{" "}
                        {role}
                      </label>
                    ))}
                  </div>
                  <span className="hint">chat: text turns, and the fast, fallback and vision jobs. live: Gemini Live voice.</span>
                </div>
              )}

              <div className="md-block" data-field="reasoningLevels" tabIndex={-1} role="group" aria-label="Reasoning levels" {...described("reasoningLevels")}>
                <span className="md-label">Reasoning levels</span>
                {draft.levels.length === 0 && <span className="hint">{draft.smart ? "The built-in list is empty: add a level to give it one." : "None."}</span>}
                <LevelsEditor levels={draft.levels} onChange={setLevels} />
                {message("reasoningLevels")}
              </div>

              <div className="md-block">
                <label className={`md-field${draft.mapping.trim() && draft.smart ? " md-override" : ""}`}>
                  <span className="md-label">Reasoning parameter mapping</span>
                  <span className="md-input">
                    <textarea
                      className="md-json"
                      data-field="reasoningPatches"
                      spellCheck={false}
                      placeholder={draft.smart ? (inherited && Object.keys(inherited.reasoningPatches).length ? JSON.stringify(inherited.reasoningPatches, null, 2) : "inherit") : undefined}
                      value={draft.mapping}
                      onChange={(e) => update({ ...draft, mapping: e.target.value })}
                      {...described("reasoningPatches")}
                    />
                    {override(draft.mapping.trim() !== "")}
                  </span>
                </label>
                <span className="hint">An object: a level and the patch of the request body sent for it.</span>
                {message("reasoningPatches")}
              </div>
            </div>
          )}
        </div>
      </form>
    </Dialog>
  );
}
