// "Find models" (local-models.md section 10): search the Hub by name, author or a pasted link, GGUF repositories
// only, and the token for gated ones. A hit opens the dialog; nothing is downloaded from here.
import { useState } from "react";
import Select from "../Select";
import { Badge, GroupCard, Row } from "../ui";
import type { Hit } from "./hub-api";

export interface FindState {
  q: string;
  sort: "downloads" | "recent";
  hits: Hit[];
  next: string | null;
  searched: boolean;
  error: string | null;
  loading: boolean;
}

export interface FindActions {
  search: (q: string, sort: "downloads" | "recent") => void;
  more: () => void;
  open: (id: string) => void;
  addToList: (id: string) => void;
  inList: (id: string) => boolean;
  tokenSet: boolean;
  saveToken: (token: string) => void;
  clearToken: () => void;
  busy: boolean;
}

const count = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n));

export default function Find({ st, actions }: { st: FindState; actions: FindActions }) {
  const [q, setQ] = useState(st.q);
  const [sort, setSort] = useState(st.sort);
  const [token, setToken] = useState("");
  return (
    <GroupCard title="Find models" description="Search Hugging Face by name, author, or a pasted repository link. Only GGUF repositories are listed. Nothing is downloaded from here.">
      <Row label="Search" stacked>
        <form
          className="lm-dir"
          onSubmit={(e) => {
            e.preventDefault();
            actions.search(q, sort);
          }}
        >
          <input type="search" aria-label="Search the Hub" placeholder="qwen3 coder, an author, or https://huggingface.co/author/repo" value={q} onChange={(e) => setQ(e.target.value)} />
          <Select aria-label="Sort by" value={sort} onChange={(e) => setSort(e.target.value as "downloads" | "recent")}>
            <option value="downloads">Most downloaded</option>
            <option value="recent">Recently updated</option>
          </Select>
          <button type="submit" className="primary" disabled={st.loading || q.trim() === ""}>
            Search
          </button>
        </form>
      </Row>
      {st.error && (
        <p className="lm-error" role="alert">
          {st.error}
        </p>
      )}
      {st.searched && !st.error && st.hits.length === 0 && <p className="hint lm-none">Nothing found for that. Try fewer words, or the author's name.</p>}
      {st.hits.length > 0 && (
        <div className="lm-list" role="list" aria-label="Search results">
          {st.hits.map((h) => (
            <div key={h.id} className="lm-row lm-hit" data-id={h.id}>
              <div className="lm-main">
                <div className="lm-title">
                  <span className="lm-name">{h.id.split("/")[1]}</span>
                  {h.license && <Badge tone="neutral">{h.license}</Badge>}
                </div>
                <div className="lm-meta">
                  <span>{h.author}</span>
                  <span>{count(h.downloads)} downloads</span>
                  <span>{count(h.likes)} likes</span>
                  {h.createdAt && <span>created {h.createdAt.slice(0, 10)}</span>}
                </div>
              </div>
              <div className="lm-side">
                <div className="lm-actions">
                  <button type="button" onClick={() => actions.open(h.id)}>
                    Open
                  </button>
                  <button type="button" disabled={actions.busy || actions.inList(h.id)} onClick={() => actions.addToList(h.id)}>
                    {actions.inList(h.id) ? "In my list" : "Add to my list"}
                  </button>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
      {st.next && (
        <div className="lm-more">
          <button type="button" disabled={st.loading} onClick={actions.more}>
            More results
          </button>
        </div>
      )}
      <Row label="Hugging Face token" hint={actions.tokenSet ? "A token is saved in the keyring. It is sent to huggingface.co only, and never shown." : "Only for gated repositories (their licence is accepted on huggingface.co first). Kept in the keyring."} stacked>
        <div className="lm-dir">
          <input type="password" autoComplete="off" aria-label="Hugging Face token" placeholder={actions.tokenSet ? "Saved: paste a new one to replace it" : "hf_..."} value={token} onChange={(e) => setToken(e.target.value)} />
          <button
            type="button"
            disabled={actions.busy || token.trim().length < 8}
            onClick={() => {
              actions.saveToken(token.trim());
              setToken("");
            }}
          >
            Save token
          </button>
          {actions.tokenSet && (
            <button type="button" className="danger" disabled={actions.busy} onClick={actions.clearToken}>
              Remove
            </button>
          )}
        </div>
      </Row>
    </GroupCard>
  );
}
