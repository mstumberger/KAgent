// Settings -> Models -> Strata (local-models.md section 13H): whether the owner's own Strata is installed and runs, one click to use
// it as a provider, and its saved services. Everything the daemon says is shown as text; nothing is sent to that server before the click.
import CardState from "../form/CardState";
import { localModelsApi, strataProvider, type StrataServer } from "../local-models/api";
import StrataServices from "../local-models/StrataServices";
import { useAct } from "../local-models/useAct";
import { useMachine } from "../local-models/useMachine";
import StatusCard from "../parts/StatusCard";
import type { SectionProps } from "../registry";
import { SectionPage, type BadgeTone } from "../ui";
import "../local-models/local-models.css";

const STATE: Record<StrataServer["state"], { label: string; tone: BadgeTone }> = {
  running: { label: "Running", tone: "ok" },
  noPort: { label: "Started, no port seen yet", tone: "warn" },
  stopped: { label: "Installed, not running", tone: "neutral" },
  notInstalled: { label: "Not installed", tone: "neutral" },
};

export default function Strata({ title, description }: SectionProps) {
  const { view, load } = useMachine();
  const { busy, act } = useAct(load.reload);
  const strata = view?.runtimes?.strata ?? null;
  const offer = strata && strataProvider(strata);
  const facts = strata
    ? [
        ...(strata.version ? [{ label: "Version", value: <code>{strata.version}</code> }] : []),
        ...(strata.url ? [{ label: "Address", value: <code>{strata.url}</code> }] : []),
      ]
    : [];
  return (
    <SectionPage
      title={title}
      description={description}
      actions={
        <button type="button" disabled={busy} aria-busy={load.loading} onClick={load.reload}>
          Refresh
        </button>
      }
    >
      <CardState load={load}>
        {strata && (
          <div data-strata={strata.state}>
            <StatusCard title="Strata server" state={STATE[strata.state]} text={strata.text} facts={facts}>
              {offer && (
                <button
                  type="button"
                  className="primary"
                  disabled={busy}
                  title="Adds it in Settings, Models, and reads its list of models"
                  onClick={() => void act("Use this server", () => localModelsApi.useOwnServer(offer), "Added: its models are in Settings -> Models")}
                >
                  Use this server
                </button>
              )}
            </StatusCard>
          </div>
        )}
      </CardState>
      {strata?.installed && <StrataServices busy={busy} act={act} onChanged={load.reload} />}
    </SectionPage>
  );
}
