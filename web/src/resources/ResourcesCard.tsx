// The card "GPU and memory" of System, Overview (docs/specs/resources.md section 4). Read when it is shown and after a run; nothing polls.
import { useEffect, useState } from "react";
import { api, ApiError } from "../api";
import { gb, type Held, type Reading } from "./api";
import FreeButton from "./FreeButton";

const KIND: Record<Held["kind"], string> = { ownRouter: "KAgent's router", router: "your router", ollama: "Ollama", helper: "helper", daemon: "daemon" };

function Bar({ label, used, total }: { label: string; used: number; total: number }) {
  const pct = total > 0 ? Math.min(100, (used / total) * 100) : 0;
  return (
    <div className="fr-bar-row">
      <span className="fr-label">{label}</span>
      <div className="fr-bar" role="img" aria-label={`${label}: ${gb(used)} used of ${gb(total)}`}>
        <span style={{ width: `${pct}%` }} />
      </div>
      <span className="hint">
        {gb(used)} of {gb(total)}
      </span>
    </div>
  );
}

export default function ResourcesCard() {
  const [r, setR] = useState<Reading | null>(null);
  const [error, setError] = useState("");
  const load = async () => {
    try {
      setR(await api.get<Reading>("/api/resources"));
      setError("");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  useEffect(() => {
    void load();
  }, []);
  if (!r)
    return error ? (
      <div className="hc-error" role="alert">
        {error}
      </div>
    ) : null;
  return (
    <section className="card resources">
      <h3>GPU and memory</h3>
      {r.gpus.map((g) => (
        <Bar key={g.index} label={g.name} used={g.usedMb} total={g.totalMb} />
      ))}
      {r.gpus.length === 0 && <div className="hint">No graphics card was read.</div>}
      {r.memory.swapTotalMb !== null && r.memory.swapUsedMb !== null && <Bar label="Swap" used={r.memory.swapUsedMb} total={r.memory.swapTotalMb} />}
      <table className="fr-held">
        <thead>
          <tr>
            <th>Held by KAgent and its model servers</th>
            <th>GPU</th>
            <th>RAM</th>
            <th>Swap</th>
          </tr>
        </thead>
        <tbody>
          {r.held.map((h) => (
            <tr key={h.id} data-kind={h.kind}>
              <td>
                {h.name} <span className="hint">{KIND[h.kind]}, {h.state}{h.busy ? ", busy" : ""}</span>
              </td>
              <td>{gb(h.gpuMb)}</td>
              <td>{gb(h.ramMb)}</td>
              <td>{gb(h.swapMb)}</td>
            </tr>
          ))}
          <tr className="fr-others">
            <td>Other programs</td>
            <td>{gb(r.others.gpuMb)}</td>
            <td />
            <td>{gb(r.others.swapMb)}</td>
          </tr>
        </tbody>
      </table>
      <FreeButton onDone={() => void load()} />
    </section>
  );
}
