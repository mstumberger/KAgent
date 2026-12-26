// "Datasets from Hugging Face" (datasets.md section 12): type a dataset, look at it, read what the card says, choose, tick the licence, download.
// Nothing is asked of the Hub before the press. The list of what was taken is read once and again every 2 s only while an item downloads or
// prepares. Everything the daemon sends from the Hub is data: it is drawn as text.
import { useCallback, useEffect, useRef, useState } from "react";
import { GroupCard } from "../ui";
import HubChoose from "./HubChoose";
import HubItems from "./HubItems";
import HubPreview from "./HubPreview";
import HubRows from "./HubRows";
import { hubApi, type Item, type Limits, type Preview } from "./hub-api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function HubDataset() {
  const [repo, setRepo] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [items, setItems] = useState<Item[]>([]);
  const [limits, setLimits] = useState<Limits | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const asked = useRef(0);

  const load = useCallback(() => {
    hubApi
      .list()
      .then((l) => {
        setItems(l.items);
        setLimits(l.limits);
        setListError(null);
      })
      .catch((e: unknown) => {
        setListError(reason(e));
      });
  }, []);
  useEffect(() => {
    load();
  }, [load]);

  // The poll: only while an item downloads or prepares; the cleanup clears it.
  const active = items.some((i) => i.state === "downloading" || i.state === "preparing");
  useEffect(() => {
    if (!active) return;
    const t = setInterval(load, 2000);
    return () => {
      clearInterval(t);
    };
  }, [active, load]);

  const look = () => {
    const n = ++asked.current;
    setAsking(true);
    setError(null);
    setPreview(null);
    hubApi
      .preview(repo.trim())
      .then((p) => {
        if (n === asked.current) setPreview(p);
      })
      .catch((e: unknown) => {
        if (n === asked.current) setError(reason(e));
      })
      .finally(() => {
        if (n === asked.current) setAsking(false);
      });
  };

  return (
    <GroupCard title="Datasets from Hugging Face" description="Look at a dataset before anything is downloaded: its licence as the card states it, its files and its first rows. Only your click on Download takes it.">
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          if (repo.trim() && !asking) look();
        }}
      >
        <input aria-label="Dataset on Hugging Face" placeholder="author/name" value={repo} onChange={(e) => setRepo(e.target.value)} />
        <button type="submit" disabled={!repo.trim() || asking}>
          Look at it
        </button>
      </form>
      {asking && <p className="hint" data-testid="hub-asking">Asking the Hub...</p>}
      {error && (
        <p className="ui-inline-bad td-hub-wrap" role="alert" data-testid="hub-error">
          {error}
        </p>
      )}
      {preview && (
        <div key={preview.previewId}>
          <HubPreview p={preview} />
          {!preview.gatedText && (
            <>
              <HubRows p={preview} />
              <HubChoose
                p={preview}
                limits={limits}
                onStarted={(item) => {
                  setItems((xs) => [item, ...xs.filter((x) => x.key !== item.key)]);
                  load();
                }}
              />
            </>
          )}
        </div>
      )}
      {listError && <p className="ui-inline-bad td-hub-wrap" data-testid="hub-list-error">{listError}</p>}
      <HubItems items={items} onChanged={load} />
    </GroupCard>
  );
}
