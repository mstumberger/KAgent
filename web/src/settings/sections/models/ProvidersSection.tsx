// Models -> Providers (ui-settings.md section 29): the list of the owner's providers, and at
// `/settings/models/<id>` one of them as a screen of its own.
import { useState, type ReactNode } from "react";
import Icon from "../../../components/Icon";
import { api, type NewProvider, type ProviderView } from "../../../api";
import { quiet } from "../../../router/quiet";
import { getStore, setPlace, useStore } from "../../../store";
import CardState from "../../form/CardState";
import DetailPage from "../../parts/DetailPage";
import type { SectionProps } from "../../registry";
import "./providers.css";
import { EmptyState, GroupCard, SectionPage } from "../../ui";
import { useSettingPatch } from "../../useSettingPatch";
import AddProvider from "./AddProvider";
import ProviderCard from "./ProviderCard";
import ProviderList from "./ProviderList";
import { useProviders } from "./useProviders";
import type { Run } from "./present";

export default function ProvidersSection({ title, description, below }: SectionProps & { below?: ReactNode }) {
  const { state, placeId } = useStore();
  const { report } = useSettingPatch();
  const { load, templates, providers, switching, setEnabled, append, drop } = useProviders();
  const [adding, setAdding] = useState(false);
  const [working, setWorking] = useState(false);

  /** Run something on a provider, then read the providers again and show the result in the header. */
  const run: Run = async (label, fn) => {
    setWorking(true);
    try {
      report((await fn()) || `${label} done`);
    } catch (e) {
      report(`${label} failed: ${e instanceof Error ? e.message : String(e)}`, true);
    } finally {
      load.reload();
      setWorking(false);
    }
  };

  const add = (request: NewProvider) =>
    void run("Add provider", async () => {
      const r = await api.post<ProviderView>("/api/providers", request);
      if (request.apiKey || request.templateId === "ollama") await api.post(`/api/providers/${r.id}/fetch-models`).catch(() => undefined);
      setAdding(false);
      append(r);
      // Opened only when the owner is still on the list.
      if (getStore().settingsSection === "models" && !getStore().placeId) setPlace(r.id);
      return "Provider added";
    });

  const back = () => setPlace(null);

  if (placeId) {
    const p = providers.find((x) => x.id === placeId);
    if (p)
      return (
        <ProviderCard
          key={p.id}
          p={p}
          template={templates.find((t) => t.id === p.templateId)}
          settings={state?.settings}
          busy={working}
          switching={switching.includes(p.id)}
          run={run}
          reload={load.reload}
          onBack={back}
          onEnabled={(v) => void setEnabled(p.id, v)}
          onDelete={() =>
            void run("Delete", async () => {
              await api.del(`/api/providers/${p.id}`);
              // The address of the deleted provider is replaced by the list's.
              if (getStore().placeId === p.id) quiet(() => setPlace(null));
              drop(p.id);
            })
          }
        />
      );
    return (
      <DetailPage back={{ label: "providers", onBack: back }} title="Provider">
        <CardState load={load}>{!load.loading && <EmptyState title="This provider does not exist any more." actions={<button onClick={back}>Back to providers</button>} />}</CardState>
      </DetailPage>
    );
  }

  const addButton = (
    <button disabled={working || adding || !load.data} onClick={() => setAdding(true)}>
      <Icon name="plus" size={14} />
      Add provider
    </button>
  );
  return (
    <SectionPage
      title={title}
      description={description}
      wide
      actions={
        <>
          <button disabled={working || load.loading} onClick={load.reload}>
            Refresh
          </button>
          {addButton}
        </>
      }
    >
      <CardState load={load}>
        {adding ? (
          <section className="ui-card">
            <AddProvider templates={templates} existing={providers} busy={working} onAdd={add} onCancel={() => setAdding(false)} />
          </section>
        ) : providers.length === 0 ? (
          <EmptyState title="No provider" hint="Add one to give KAgent a model." />
        ) : (
          <GroupCard>
            <ProviderList
              providers={providers}
              busy={working}
              switching={switching}
              onOpen={(id) => setPlace(id)}
              onEnabled={(id, v) => void setEnabled(id, v)}
              onReorder={(order) => void run("Reorder providers", async () => void (await api.put("/api/providers/order", { order })))}
            />
          </GroupCard>
        )}
      </CardState>
      {below}
    </SectionPage>
  );
}
