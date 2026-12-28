// Workflows (workflows.md section 12): the definitions, shipped and the owner's, a form for his own, and the schedule that starts a
// run. The daemon validates every write; what it refuses is shown under the step it names.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { useStore } from "../../store";
import type { PickerModel } from "../../picker";
import { withRoutes, type RouteListed } from "../../routes";
import type { SectionProps } from "../registry";
import { Badge, Confirm, EmptyState, ListDetail, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { workflowsApi, type Definition, type Invalid, type Listed, type Row } from "../workflows/api";
import DefinitionForm from "../workflows/DefinitionForm";
import ScheduleCard from "../workflows/ScheduleCard";
import StepsTable from "../workflows/StepsTable";
import { Approvals, ChecksTable } from "../workflows/Checks";
import { SandboxCard } from "../workflows/Sandbox";
import { BudgetTable } from "../workflows/Budget";
import Scorecard from "../workflows/Scorecard";
import BacktestCard from "../workflows/BacktestCard";
import PushCard from "../workflows/PushCard";
import ReadinessCard from "../workflows/ReadinessCard";
import Triggers from "../workflows/Triggers";
import "../workflows/workflows.css";

type Item = { key: string; workflow?: Row; broken?: Invalid };

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
const blank = (): Definition => ({ name: "", description: "", steps: [{ id: "plan", role: "planner", worker: { kind: "subagent", profile: "planner" }, gate: "owner" }, { id: "build", role: "implementer", for_each: "task", parallel: 1, worker: { kind: "subagent", profile: "implementer" } }, { id: "review", role: "reviewer", for_each: "task", worker: { kind: "subagent", profile: "reviewer" }, on_changes: { back_to: "build", max_rounds: 3, then: "owner" } }, { id: "wrap", role: "orchestrator", do: "summary" }] });
// What the form edits. The budget is set in the file and the form keeps it: a definition that is saved without it would lose its limits.
const definitionOf = (r: Row): Definition => ({ name: r.name, description: r.description, steps: r.steps, checks: r.checks ?? [], ...(r.budget && Object.keys(r.budget).length > 0 ? { budget: r.budget } : {}) });

export default function Workflows({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  const tick = useStore().tasksTick;
  const [list, setList] = useState<Listed | null>(null);
  const [loadError, setLoadError] = useState("");
  const [round, setRound] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [mode, setMode] = useState<"view" | "edit" | "new">("view");
  const [draft, setDraft] = useState<Definition | null>(null);
  const [working, setWorking] = useState(false);
  const [serverError, setServerError] = useState<string | undefined>();
  const [confirmDelete, setConfirmDelete] = useState<Item | null>(null);
  const [models, setModels] = useState<PickerModel[]>([]);

  // Read on opening, after a change made here (`round`) and when a task ran (`tasksTick`: a schedule's runs).
  useEffect(() => {
    let open = true;
    workflowsApi.list().then(
      (next) => {
        if (open) {
          setList(next);
          setLoadError("");
        }
      },
      (e: unknown) => {
        if (open) setLoadError(why(e));
      },
    );
    return () => {
      open = false;
    };
  }, [round, tick]);
  useEffect(() => {
    let open = true;
    void api.get<{ chat?: PickerModel[]; routes?: RouteListed[] }>("/api/models").then(
      (m) => {
        if (open) setModels(withRoutes(m.chat ?? [], m.routes, "chat"));
      },
      () => {},
    );
    return () => {
      open = false;
    };
  }, []);

  const items: Item[] = [...(list?.workflows ?? []).map((workflow) => ({ key: workflow.name, workflow })), ...(list?.invalid ?? []).map((broken) => ({ key: `file:${broken.file}`, broken }))];
  const picked = mode === "new" ? null : (items.find((i) => i.key === selected) ?? items[0] ?? null);
  const reload = () => setRound((n) => n + 1);

  /** A write: its result goes to the header; why it failed, or null when it worked. */
  const act = async (what: string, run: () => Promise<string>): Promise<string | null> => {
    setWorking(true);
    try {
      report(await run());
      return null;
    } catch (e) {
      report(`${what} failed: ${why(e)}`, true);
      return why(e);
    } finally {
      setWorking(false);
      reload();
    }
  };
  const open = (key: string | null) => {
    setSelected(key);
    setMode("view");
    setDraft(null);
    setServerError(undefined);
  };
  const save = async (def: Definition) => {
    setServerError(undefined);
    const failed = await act("Saving", async () => {
      if (mode === "new") await workflowsApi.create(def);
      else await workflowsApi.replace(def.name, def);
      return `Saved ${def.name}`;
    });
    if (failed === null) open(def.name);
    else setServerError(failed);
  };
  const duplicate = async (name: string) => {
    let copy = "";
    const failed = await act("Duplicating", async () => {
      copy = (await workflowsApi.duplicate(name)).name;
      return `Made ${copy}`;
    });
    if (failed === null) {
      // The copy opens in the form: it is the owner's to change.
      const row = (await workflowsApi.list().catch(() => null))?.workflows.find((x) => x.name === copy);
      setSelected(copy);
      setDraft(row ? definitionOf(row) : null);
      setMode(row ? "edit" : "view");
    }
  };
  const remove = async () => {
    const target = confirmDelete;
    setConfirmDelete(null);
    if (!target) return;
    const name = target.workflow?.name ?? target.broken?.file.replace(/\.ya?ml$/, "") ?? "";
    const failed = await act(`Deleting ${name}`, async () => {
      await workflowsApi.remove(name);
      return `Deleted ${name}`;
    });
    if (failed === null) open(null);
  };

  const renderRow = (i: Item) =>
    i.broken ? (
      <span className="sb-row broken">
        <span className="sb-name">
          {i.broken.file}
          <Badge tone="bad">not valid</Badge>
        </span>
        <span className="sb-desc">{i.broken.reason}</span>
      </span>
    ) : (
      <span className="sb-row">
        <span className="sb-name">
          {i.workflow?.name}
          <Badge tone={i.workflow?.shipped ? "neutral" : "accent"}>{i.workflow?.shipped ? "Shipped" : "Yours"}</Badge>
          {i.workflow?.schedule?.enabled && <span className="wf-dot" title="Scheduled" aria-label="Scheduled" />}
        </span>
        <span className="sb-desc">{i.workflow?.description}</span>
      </span>
    );

  const w = picked?.workflow;
  const detail =
    mode === "new" || (mode === "edit" && draft) ? (
      <DefinitionForm key={mode === "new" ? "new" : draft?.name} initial={mode === "new" ? blank() : (draft as Definition)} isNew={mode === "new"} workers={list?.workers ?? { subagent: [], coder: [] }} models={models} busy={working} serverError={serverError} onSave={(d) => void save(d)} onCancel={() => open(selected)} />
    ) : w ? (
      <div className="sb-detail" data-workflow={w.name}>
        <div className="sb-detail-head">
          <h3>{w.name}</h3>
          <Badge tone={w.shipped ? "neutral" : "accent"}>{w.shipped ? "Shipped" : "Yours"}</Badge>
        </div>
        <p>{w.description}</p>
        {w.shipped && <p className="hint">A shipped workflow is read-only. Duplicate it to make your own and change that.</p>}
        <StepsTable steps={w.steps} />
        <ChecksTable checks={w.checks ?? []} />
        <BudgetTable budget={w.budget} steps={w.steps} />
        <div className="row">
          <button disabled={working} onClick={() => void duplicate(w.name)}>
            Duplicate
          </button>
          {!w.shipped && (
            <>
              <button
                disabled={working}
                onClick={() => {
                  setDraft(definitionOf(w));
                  setServerError(undefined);
                  setMode("edit");
                }}
              >
                Edit
              </button>
              <button className="danger sb-delete" disabled={working} onClick={() => setConfirmDelete(picked)}>
                Delete
              </button>
            </>
          )}
        </div>
        <ScheduleCard key={`${w.name}:${w.schedule?.id ?? ""}:${w.schedule?.scheduleText ?? ""}:${w.schedule?.goal ?? ""}`} name={w.name} schedule={w.schedule} onChanged={(m) => { report(m); reload(); }} />
      </div>
    ) : picked?.broken ? (
      <div className="sb-detail" data-broken={picked.broken.file}>
        <div className="sb-detail-head">
          <h3>{picked.broken.file}</h3>
          <Badge tone="bad">Never run</Badge>
        </div>
        <p className="hint" role="alert">
          The daemon does not use this file: {picked.broken.reason}
        </p>
        <p className="hint">Fix it in the workflows folder of KAgent's config (it is read again on every request), or delete it here.</p>
        <div className="row">
          <button className="danger" onClick={() => setConfirmDelete(picked)}>
            Delete file
          </button>
        </div>
      </div>
    ) : list ? (
      <EmptyState title="No workflows" hint="The shipped ones are built in. Make your own with New workflow." />
    ) : (
      <EmptyState title={loadError ? "The daemon did not answer" : "Loading"} hint={loadError || "Reading the workflows."} />
    );

  return (
    <SectionPage title={title} description={description}>
      {list && list.invalid.length > 0 && (
        <p className="sb-error" role="alert" data-error="invalid-files">
          {list.invalid.length === 1 ? "A file in the workflows folder is not used and will never run: " : `${list.invalid.length} files in the workflows folder are not used and will never run: `}
          {list.invalid.map((i) => i.file).join(", ")}.
        </p>
      )}
      <ListDetail
        actions={
          <button
            className="primary"
            disabled={mode === "new"}
            onClick={() => {
              setMode("new");
              setServerError(undefined);
            }}
          >
            New workflow
          </button>
        }
        detail={detail}
        empty={loadError ? "The daemon did not answer." : list ? "No workflows." : "Loading..."}
        items={items}
        keyOf={(i) => i.key}
        label="Workflows"
        onSelect={(i) => open(i.key)}
        renderRow={renderRow}
        selectedKey={picked?.key ?? null}
      />
      {loadError && (
        <p className="sb-error" role="alert">
          {loadError}
        </p>
      )}
      <SandboxCard round={round} onChanged={(m, bad) => report(m, bad)} />
      <PushCard />
      <ReadinessCard />
      <Triggers onChanged={(m) => report(m)} />
      <BacktestCard />
      <Approvals round={round} onChanged={(m, bad) => report(m, bad)} />
      <Scorecard onChanged={(m, bad) => report(m, bad)} />
      {confirmDelete && (
        <Confirm
          body={confirmDelete.workflow ? `The file ${confirmDelete.workflow.name}.yaml is deleted${confirmDelete.workflow.schedule ? ", and its schedule with it" : ""}. Runs that started from it go on.` : `The file ${confirmDelete.broken?.file} is deleted.`}
          confirmLabel="Delete"
          danger
          onCancel={() => setConfirmDelete(null)}
          onConfirm={() => void remove()}
          title={confirmDelete.workflow ? `Delete ${confirmDelete.workflow.name}?` : "Delete this file?"}
        />
      )}
    </SectionPage>
  );
}
