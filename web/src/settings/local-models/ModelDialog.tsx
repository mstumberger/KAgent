// The dialog of one Hub repository (local-models.md section 10): its facts, the card as plain text, and its
// files with where each fits and one recommended. The card is data from the Hub: it is shown as text in a <pre>,
// no markup is interpreted, no image is loaded, and a link in it opens only when you press it.
import { Badge, type BadgeTone } from "../ui";
import Dialog from "../dialog";
import { size, type PlaceClass } from "./api";
import { linksIn, type HubFileRow, type RepoView } from "./hub-api";

const PLACE: Record<PlaceClass, { label: string; tone: BadgeTone }> = {
  oneCard: { label: "Fits one card", tone: "ok" },
  allCards: { label: "Fits all cards", tone: "ok" },
  offload: { label: "With offload", tone: "warn" },
  cpu: { label: "Processor only", tone: "warn" },
  tooBig: { label: "Too big", tone: "neutral" },
};

export interface DialogActions {
  busy: boolean;
  download: (repo: string, file: string) => void;
  addToList: (repo: string, file: string | null) => void;
  inList: boolean;
  close: () => void;
}

function FileLine({ repo, f, actions }: { repo: RepoView; f: HubFileRow; actions: DialogActions }) {
  const place = PLACE[f.placement.class];
  const blocked = f.exists ? "Already in the library" : f.reason;
  const needsToken = repo.gated !== "no" && !repo.tokenSet;
  return (
    <tr data-file={f.file} data-recommended={f.recommended ? "1" : "0"}>
      <td className="lm-fname">
        <code>{f.file}</code>
        {f.recommended && <Badge tone="accent">Recommended for this machine</Badge>}
      </td>
      <td>{f.quantisation ?? "?"}</td>
      <td className="num">{size(f.sizeMb)}</td>
      <td>
        <Badge tone={place.tone}>
          <span title={f.placement.note ?? undefined}>{place.label}</span>
        </Badge>
      </td>
      <td>
        <button type="button" className="primary" disabled={actions.busy || !!blocked || needsToken} title={blocked ?? (needsToken ? "This repository is gated: save a token first" : `Download ${f.file}`)} onClick={() => actions.download(repo.id, f.file)}>
          Download
        </button>
      </td>
    </tr>
  );
}

export default function ModelDialog({ repo, error, actions }: { repo: RepoView | null; error: string | null; actions: DialogActions }) {
  const title = repo ? repo.id : "Model";
  const links = repo?.card ? linksIn(repo.card) : [];
  return (
    <Dialog
      title={title}
      wide
      onClose={actions.close}
      footer={
        repo && (
          <>
            <a href={repo.link} target="_blank" rel="noopener noreferrer" className="hint">
              Open on huggingface.co
            </a>
            <span className="spacer" />
            <button type="button" disabled={actions.busy || actions.inList} onClick={() => actions.addToList(repo.id, repo.files.find((f) => f.recommended)?.file ?? null)}>
              {actions.inList ? "In my list" : "Add to my list"}
            </button>
          </>
        )
      }
    >
      {error && (
        <p className="lm-error" role="alert">
          {error}
        </p>
      )}
      {!repo && !error && <p className="hint">Reading the repository...</p>}
      {repo && (
        <div className="lm-dialog" data-repo={repo.id}>
          {repo.license.warnings.map((w) => (
            <p key={w} className="lm-warning" role="note">
              {w}
            </p>
          ))}
          <dl className="lm-facts">
            <dt>Author</dt>
            <dd>{repo.author}</dd>
            <dt>Licence</dt>
            <dd>{repo.license.id ?? "not stated"}</dd>
            {repo.baseModels.length > 0 && (
              <>
                <dt>Base model</dt>
                <dd>{repo.baseModels.join(", ")}</dd>
              </>
            )}
            {repo.architecture && (
              <>
                <dt>Architecture</dt>
                <dd>
                  {repo.architecture}
                  {repo.sparse ? " (mixture of experts)" : ""}
                  {repo.contextLength ? `, context ${repo.contextLength.toLocaleString("en-US")}` : ""}
                  {repo.parameters ? `, ${(repo.parameters / 1e9).toFixed(1)}B parameters` : ""}
                </dd>
              </>
            )}
            <dt>On the Hub</dt>
            <dd>
              {repo.downloads.toLocaleString("en-US")} downloads, {repo.likes.toLocaleString("en-US")} likes{repo.lastModified ? `, updated ${repo.lastModified.slice(0, 10)}` : ""}
            </dd>
            <dt>Stored in</dt>
            <dd>
              <code>{repo.storedIn}</code>
            </dd>
          </dl>
          <h4>Files</h4>
          {repo.files.length === 0 ? (
            <p className="hint">This repository has no .gguf file.</p>
          ) : (
            <div className="lm-table">
              <table aria-label="Files">
                <thead>
                  <tr>
                    <th>File</th>
                    <th>Quantisation</th>
                    <th>Size</th>
                    <th>Fits</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {repo.files.map((f) => (
                    <FileLine key={f.file} repo={repo} f={f} actions={actions} />
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {repo.companions.length > 0 && (
            <p className="hint">
              Companion files (a vision projector, an importance matrix) are not models: {repo.companions.map((c) => c.file).join(", ")}.
            </p>
          )}
          <h4>Card</h4>
          {repo.card ? (
            <>
              <p className="hint">The text of the repository's README, shown as plain text. It is the author's, not KAgent's, and is never given to a model.</p>
              <pre className="lm-card" aria-label="Model card">
                {repo.card}
              </pre>
              {repo.cardCut && <p className="hint">The card is longer than what is shown here.</p>}
              {links.length > 0 && (
                <div className="lm-links">
                  <span className="hint">Links in the card (they open in your browser when you press them):</span>
                  <ul>
                    {links.map((l) => (
                      <li key={l}>
                        <a href={l} target="_blank" rel="noopener noreferrer">
                          {l}
                        </a>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </>
          ) : (
            <p className="hint">No card could be read for this repository.</p>
          )}
        </div>
      )}
    </Dialog>
  );
}
