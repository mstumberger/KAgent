// What the run ran with (workflows.md section 28): the hashes of its definition and checks, the profile and model of each worker, and the
// button "Re-run with the same pins", which starts a new run from the record, not from today's files. A run of before the pins were
// recorded says so and has no button; one whose pinned model, profile or folder is gone says which, and the button is off.
import { useState } from "react";
import { errorMessage, runsApi, type PinsFull, type Run } from "./api";

export function PinsCard({ run, onError, onOpen }: { run: Run; onError: (m: string) => void; onOpen?: (id: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [full, setFull] = useState<PinsFull | null>(null);
  const pins = run.pins;
  if (!pins) {
    return (
      <div className="rn-pins" data-testid="run-pins">
        <h3>Pins</h3>
        <p className="rn-none" data-testid="run-pins-none">This run was made before runs recorded what they ran with. It has no pins and cannot be run again with the same ones.</p>
      </div>
    );
  }
  const rerun = () => {
    if (busy) return;
    setBusy(true);
    runsApi.rerun(run.id).then(
      (r) => {
        onError("");
        onOpen?.(r.id);
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  const open = () => {
    runsApi.pins(run.id).then(setFull, (e) => onError(errorMessage(e)));
  };
  const can = run.rerun?.ok === true;
  return (
    <div className="rn-pins" data-testid="run-pins">
      <h3>Pins</h3>
      <table aria-label="What the run ran with">
        <tbody>
          <tr>
            <th scope="row">Workflow</th>
            <td>
              <code data-pin="definition" title={pins.definitionHash}>{pins.definitionShort}</code> {run.definition.name}
            </td>
          </tr>
          <tr>
            <th scope="row">Checks</th>
            <td>
              <code data-pin="checks" title={pins.checksHash}>{pins.checksShort}</code> {pins.checks} command{pins.checks === 1 ? "" : "s"}
            </td>
          </tr>
          <tr>
            <th scope="row">Program</th>
            <td>KAgent {pins.engine}</td>
          </tr>
          {pins.models.map((m) => (
            <tr key={m.who}>
              <th scope="row">{m.who}</th>
              <td data-pin-model={m.who}>{m.model || "the conversation's model"}</td>
            </tr>
          ))}
          {pins.profiles.map((p) => (
            <tr key={`${p.kind}:${p.name}`}>
              <th scope="row">Profile</th>
              <td data-pin-profile={p.name}>
                {p.name} ({p.kind}) <code title={p.hash}>{p.short}</code>
                {p.recorded ? (p.promptChars ? ` prompt of ${p.promptChars} characters` : "") : <span className="rn-none"> not recorded: {p.withheld}</span>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {pins.rerunOf && <p className="rn-none" data-testid="run-pins-of">A re-run of {pins.rerunOf} with its pins.</p>}
      <div className="rn-actions">
        <button type="button" disabled={!can || busy} onClick={rerun} data-testid="run-rerun">Re-run with the same pins</button>
        <button type="button" onClick={open} disabled={!!full} data-testid="run-pins-open">Show the recorded prompts</button>
      </div>
      {!can && run.rerun?.why && <p className="rn-pins-why" role="status" data-testid="run-rerun-why">{run.rerun.why}</p>}
      {full?.pins.profiles.map((p) => (
        <div key={p.name}>
          <strong>{p.name}</strong>
          {p.subagent ? <pre className="rn-pins-prompt" data-testid="run-pins-prompt">{p.subagent.prompt || "(no prompt)"}</pre> : <div className="rn-none">{p.coder ? `${p.coder.tool} ${p.coder.mode} profile` : p.withheld}</div>}
        </div>
      ))}
    </div>
  );
}
