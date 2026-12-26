// What the owner sees of a dataset before any click (datasets.md section 12): the card's facts, the licence as the card states it, the README,
// the splits and the viewer's state. Everything here came from the Hub through the daemon: it is shown as text, never as markup.
import { Badge } from "../ui";
import { bytes, datasetLink, type Preview, type ViewerView } from "./hub-api";

const list = (xs: string[]) => xs.join(", ");

/** The dataset's address as text; a link only when it has the shape the daemon builds from the checked id. */
export function Address({ p }: { p: Preview }) {
  const href = datasetLink(p.url);
  return (
    <p className="hint td-hub-wrap" data-testid="hub-url">
      {href ? (
        <a href={href} target="_blank" rel="noreferrer">
          {p.url}
        </a>
      ) : (
        p.url
      )}
    </p>
  );
}

/** The licence line: what the card says, or that it names none, and the sentence that KAgent checks nothing. */
export function Licence({ p }: { p: Preview }) {
  const c = p.card;
  const named = c.licence.length > 0 || !!c.licenceName || !!c.licenceLink;
  return (
    <div className="td-hub-licence" data-testid="hub-licence">
      {named ? (
        <p className="td-hub-wrap">
          Licence: {c.licence.length > 0 ? list(c.licence) : "other"}
          {c.licenceName ? ` (${c.licenceName})` : ""}
          {c.licenceLink ? `, ${c.licenceLink}` : ""}
        </p>
      ) : (
        <p>The card names no licence.</p>
      )}
      <p className="hint">KAgent does not check a licence: read it on the dataset's page before you use the data.</p>
      <Address p={p} />
    </div>
  );
}

function Facts({ p }: { p: Preview }) {
  const c = p.card;
  const rows: [string, string][] = [
    ["Name", c.prettyName ?? ""],
    ["Languages", list(c.languages)],
    ["Tasks", list(c.tasks)],
    ["Size", list(c.sizeCategories)],
    ["Tags", list(c.tags)],
  ];
  return (
    <dl className="td-hub-facts" data-testid="hub-facts">
      <div className="td-hub-fact">
        <dt>Dataset</dt>
        <dd>
          {p.repo} <span className="hint">at {p.revision.slice(0, 12)}</span> {c.private && <Badge tone="warn">private</Badge>}
        </dd>
      </div>
      {rows
        .filter(([, v]) => v !== "")
        .map(([k, v]) => (
          <div key={k} className="td-hub-fact">
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
    </dl>
  );
}

/** The viewer's state when it is not "ok", in words (the daemon's reason is text). */
export function ViewerState({ v }: { v: ViewerView }) {
  if (v.state === "ok") return null;
  const wait = v.state === "pending" && v.retryAfterS != null ? ` Try again in ${v.retryAfterS} s.` : "";
  return (
    <p className="hint td-hub-wrap" data-testid="hub-viewer-state" data-state={v.state}>
      {v.state === "pending" ? "The viewer is still preparing this dataset." : "The viewer has no answer for this dataset."} {v.reason ?? ""}
      {wait}
    </p>
  );
}

function Splits({ v }: { v: ViewerView }) {
  if (v.splits.length === 0) return null;
  const least = v.partial ? "at least " : "";
  return (
    <div className="td-hub-scroll">
      <table className="tr-table td-hub-splits" data-testid="hub-splits">
        <thead>
          <tr>
            <th>Config</th>
            <th>Split</th>
            <th>Rows</th>
            <th>Size</th>
          </tr>
        </thead>
        <tbody>
          {v.splits.map((s, i) => (
            <tr key={i}>
              <td>{s.config}</td>
              <td>{s.split}</td>
              <td>{s.rows != null ? `${least}${s.rows.toLocaleString("en-US")}` : ""}</td>
              <td>{s.bytesParquet != null ? `${least}${bytes(s.bytesParquet)}` : ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export default function HubPreview({ p }: { p: Preview }) {
  return (
    <div className="td-hub-preview" data-testid="hub-preview">
      {p.gatedText && (
        <p className="ui-inline-bad td-hub-wrap" role="alert" data-testid="hub-gated">
          {p.gatedText}
        </p>
      )}
      <Facts p={p} />
      <Licence p={p} />
      {p.readme && (
        <details className="td-hub-readme" data-testid="hub-readme">
          <summary>Card text (README){p.readme.cut ? " (cut at 64 KB)" : ""}</summary>
          <pre>{p.readme.text}</pre>
        </details>
      )}
      <ViewerState v={p.viewer} />
      <Splits v={p.viewer} />
    </div>
  );
}
