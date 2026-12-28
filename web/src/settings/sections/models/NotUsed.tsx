// The rows of a provider's list that no job of KAgent uses (models.md section 14.1): image, video, realtime and transcription
// models, and chat and decision models with no API KAgent speaks. Listed under their own heading, collapsed, with their kind and no switch.
import { Badge } from "../../ui";
import type { ModelRow } from "../../../api";
import { bareId } from "./present";

export default function NotUsed({ models }: { models: ModelRow[] }) {
  if (models.length === 0) return null;
  return (
    <details className="pv-notused">
      <summary>
        Not used by KAgent <span className="hint">{models.length}</span>
      </summary>
      <p className="hint">The provider lists these, and nothing in KAgent calls them: no job takes a model of these kinds yet.</p>
      <ul className="pv-model-list">
        {models.map((m) => (
          <li key={m.id} className="pv-model off">
            <span className="pv-model-id" title={m.id}>
              {bareId(m.id)}
            </span>
            <Badge tone="neutral">{m.details?.kind}</Badge>
          </li>
        ))}
      </ul>
    </details>
  );
}
