// What the Providers page reads: the templates (once while the window is open: they ship with the daemon) and the
// providers, which only an action that changes them reads again. A switch changes its own row at once.
import { useState } from "react";
import { api, type ProviderView, type Template } from "../../../api";
import { useLoad } from "../../useLoad";
import { useSettingPatch } from "../../useSettingPatch";

let templates: Promise<Template[]> | null = null;

/** A read that failed is not kept: the next one asks again. */
function readTemplates(): Promise<Template[]> {
  templates ??= api.get<{ templates: Template[] }>("/api/providers/templates").then(
    (r) => r.templates,
    (e: unknown) => {
      templates = null;
      throw e;
    },
  );
  return templates;
}

export const readProviders = () => api.get<{ providers: ProviderView[] }>("/api/providers").then((r) => r.providers);

export function useProviders() {
  const load = useLoad(async () => {
    const [list, providers] = await Promise.all([readTemplates(), readProviders()]);
    return { templates: list, providers };
  }, []);
  const { report } = useSettingPatch();
  // The rows as shown: what was read, with what was done to it since. A new read takes their place while the page is drawn.
  const [shown, setShown] = useState<{ read: unknown; rows: ProviderView[] }>({ read: null, rows: [] });
  if (load.data && shown.read !== load.data) setShown({ read: load.data, rows: load.data.providers });
  const [switching, setSwitching] = useState<string[]>([]);
  const providers = shown.rows;

  const setRows = (next: (rows: ProviderView[]) => ProviderView[]) => setShown((cur) => ({ ...cur, rows: next(cur.rows) }));
  const change = (id: string, next: (p: ProviderView) => ProviderView) => setRows((rows) => rows.map((p) => (p.id === id ? next(p) : p)));

  /** One `PUT`, this row alone; a refusal puts the switch back and is said in the header. */
  const setEnabled = async (id: string, enabled: boolean) => {
    const label = enabled ? "Enable" : "Disable";
    setSwitching((cur) => [...cur, id]);
    change(id, (p) => ({ ...p, enabled }));
    try {
      const answer = await api.put<Partial<ProviderView> | undefined>(`/api/providers/${id}`, { enabled });
      if (answer?.id === id) change(id, (p) => ({ ...p, ...answer }));
      // A read that was on its way may hold the old row.
      if (load.loading) load.reload();
      report(`${label} done`);
    } catch (e) {
      change(id, (p) => ({ ...p, enabled: !enabled }));
      report(`${label} failed: ${e instanceof Error ? e.message : String(e)}`, true);
    } finally {
      setSwitching((cur) => cur.filter((x) => x !== id));
    }
  };

  return {
    load,
    templates: load.data?.templates ?? [],
    providers,
    switching,
    setEnabled,
    /** A provider that was just added, shown before the next read answers. */
    append: (p: ProviderView) => setRows((rows) => [...rows.filter((x) => x.id !== p.id), p]),
    drop: (id: string) => setRows((rows) => rows.filter((x) => x.id !== id)),
  };
}

export type Providers = ReturnType<typeof useProviders>;
