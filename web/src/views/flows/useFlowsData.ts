// What the Flows view reads (flow-canvas.md sections 2, 5 and 7): the workflows, the triggers and which workflows have a live run.
// The workflows and the graph flows are read again when a task ran (a schedule) and on "Try again", the runs whenever the daemon says one changed.
import { useCallback, useEffect, useState } from "react";
import { useStore } from "../../store";
import { workflowsApi, type Listed } from "../../settings/workflows/api";
import { triggersApi, type Trigger, type TriggerList } from "../../settings/workflows/triggersApi";
import { runsApi } from "../runs/api";
import { runOver } from "../runs/timeData";
import { flowsApi, type FlowList } from "./flowApi";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export interface FlowsData {
  list: Listed | null;
  /** Why the list could not be read; "" when it could. */
  error: string;
  /** null: not read (yet, or it could not be: `flowsError`). */
  flows: FlowList | null;
  flowsError: string;
  triggers: Trigger[];
  triggersError: string;
  /** The triggers were asked for and answered, with a list or with a refusal: the Map then has all its boxes. */
  triggersRead: boolean;
  /** The hash of each workflow as a trigger would approve it, and the permission mode now. */
  hashes: TriggerList["workflows"];
  mode: string;
  running: ReadonlySet<string>;
  retry: () => void;
}

export function useFlowsData(): FlowsData {
  const s = useStore();
  const [list, setList] = useState<Listed | null>(null);
  const [error, setError] = useState("");
  const [flows, setFlows] = useState<FlowList | null>(null);
  const [flowsError, setFlowsError] = useState("");
  const [triggers, setTriggers] = useState<Trigger[]>([]);
  const [triggersError, setTriggersError] = useState("");
  const [triggersRead, setTriggersRead] = useState(false);
  const [hashes, setHashes] = useState<TriggerList["workflows"]>([]);
  const [mode, setMode] = useState("");
  const [running, setRunning] = useState<ReadonlySet<string>>(new Set());
  const [round, setRound] = useState(0);
  const tick = s.tasksTick;
  const runsTick = s.runsTick;

  useEffect(() => {
    let open = true;
    workflowsApi.list().then(
      (next) => {
        if (!open) return;
        setList(next);
        setError("");
      },
      (e: unknown) => {
        if (open) setError(why(e));
      },
    );
    flowsApi.list().then(
      (next) => {
        if (!open) return;
        setFlows({ flows: next.flows ?? [], invalid: next.invalid ?? [] });
        setFlowsError("");
      },
      (e: unknown) => {
        if (open) setFlowsError(why(e));
      },
    );
    triggersApi.list().then(
      (next) => {
        if (!open) return;
        setTriggers(next.triggers);
        setHashes(next.workflows);
        setMode(next.permissionMode);
        setTriggersError(next.problem ?? "");
        setTriggersRead(true);
      },
      (e: unknown) => {
        if (!open) return;
        setTriggersError(why(e));
        setTriggersRead(true);
      },
    );
    return () => {
      open = false;
    };
  }, [tick, round]);

  useEffect(() => {
    let open = true;
    const t = setTimeout(() => {
      runsApi.list().then(
        (r) => {
          if (open) setRunning(new Set(r.runs.filter((x) => !runOver(x.state)).map((x) => x.workflow)));
        },
        () => {
          // no runs list: no running marks; the workflows list says when the daemon is gone
        },
      );
    }, 80);
    return () => {
      open = false;
      clearTimeout(t);
    };
  }, [runsTick, round]);

  const retry = useCallback(() => {
    setError("");
    setRound((n) => n + 1);
  }, []);
  return { list, error, flows, flowsError, triggers, triggersError, triggersRead, hashes, mode, running, retry };
}
