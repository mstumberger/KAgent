// The Hub and the owner's list (local-models.md sections 10 and 12): the search, the dialog of a repository, the token and
// "My list".
import { useEffect, useState } from "react";
import { useLoad } from "../useLoad";
import { hubApi, picksApi, type RepoView } from "./hub-api";
import type { FindState } from "./Find";
import { useDownloadsEnded, useOffload } from "./live";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useHub() {
  const offload = useOffload();
  const picks = useLoad(() => picksApi.list(offload), [offload]);
  useDownloadsEnded(picks.reload);
  const [find, setFind] = useState<FindState>({ q: "", sort: "downloads", hits: [], next: null, searched: false, error: null, loading: false });
  const [tokenSet, setTokenSet] = useState(false);
  const [openRepo, setOpenRepo] = useState<{ id: string; view: RepoView | null; error: string | null } | null>(null);

  useEffect(() => {
    void hubApi.tokenSet().then(setTokenSet, () => setTokenSet(false));
  }, []);

  const search = async (q: string, sort: "downloads" | "recent", cursor: string | null) => {
    setFind((f) => ({ ...f, q, sort, loading: true, error: null }));
    try {
      const r = await hubApi.search(q, sort, cursor);
      setFind((f) => ({ ...f, hits: cursor ? [...f.hits, ...r.items] : r.items, next: r.next, searched: true, loading: false }));
    } catch (e) {
      setFind((f) => ({ ...f, hits: cursor ? f.hits : [], next: null, searched: true, loading: false, error: reason(e) }));
    }
  };

  const open = async (id: string) => {
    setOpenRepo({ id, view: null, error: null });
    try {
      const view = await hubApi.repo(id, offload);
      setOpenRepo((o) => (o && o.id === id ? { id, view, error: null } : o));
    } catch (e) {
      setOpenRepo((o) => (o && o.id === id ? { id, view: null, error: reason(e) } : o));
    }
  };

  return { picks, find, search, tokenSet, setTokenSet, openRepo, open, close: () => setOpenRepo(null) };
}

export type Hub = ReturnType<typeof useHub>;
