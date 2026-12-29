// The rows, status, progress and link parts of a page with sub-pages (ui-settings.md section 4), against fakes.
import Icon from "../src/components/Icon";
import { useStore } from "../src/store";
import { useDragList } from "../src/settings/dragList";
import ItemList from "../src/settings/parts/ItemList";
import ItemRow from "../src/settings/parts/ItemRow";
import LinkRow from "../src/settings/parts/LinkRow";
import MeterRow from "../src/settings/parts/MeterRow";
import ProgressRow from "../src/settings/parts/ProgressRow";
import StatusCard from "../src/settings/parts/StatusCard";
import { Badge, GroupCard } from "../src/settings/ui";
import { log } from "./fakes";

/** 90 characters, one word: nothing in it can wrap on its own. */
const LONG = "hf.co/some-organisation/An-Extremely-Long-Model-Name-35B-A3B-Instruct-GGUF:UD-IQ4_XS-00001";
const size = (mb: number) => `${mb} MB`;

export default function PartsCard() {
  const drag = useDragList(
    () => ["a", "b"],
    (order) => log("order", order),
  );
  const section = useStore().settingsSection;
  const icon = (label: string, name: string) => (
    <button type="button" aria-label={`${label} ${name}`} title={label} onClick={() => log(label, name)}>
      <Icon name={label === "Edit" ? "pencil" : "trash"} size={13} />
    </button>
  );
  const row = (id: string, name: string) => (
    <ItemRow
      name={name}
      grip={{ drag, id }}
      switch={{ checked: true, label: `${name} on`, onChange: (v) => log("switch", v) }}
      onOpen={() => log("open", name)}
      badges={<Badge tone="ok">free</Badge>}
      info="128k context"
      actions={
        <>
          {icon("Edit", name)}
          {icon("Remove", name)}
        </>
      }
    />
  );
  return (
    <>
      <GroupCard title="Items" id="card-items">
        <ItemList label="Models">
          {row("a", LONG)}
          {row("b", "short")}
        </ItemList>
        <ItemList label="Nothing" empty="No item yet.">
          {false}
        </ItemList>
      </GroupCard>
      <StatusCard title="Router" state={{ label: "Running", tone: "ok" }} text="It serves the local models." facts={[{ label: "Version", value: "b6123" }, { label: "Address", value: "127.0.0.1:8080" }]} action={<button type="button">Restart</button>} />
      <GroupCard title="Downloads" id="card-progress">
        <ProgressRow name="alpha" done={250} total={1000} format={size} state="running" onPause={() => log("pause")} onResume={() => log("resume")} onCancel={() => log("cancel")} />
        <ProgressRow name="beta" done={500} total={1000} format={size} state="paused" note="paused by you" onPause={() => log("pause")} onResume={() => log("resume")} onCancel={() => log("cancel")} />
        <ProgressRow name={LONG} done={30} total={null} format={size} state="failed" onResume={() => log("resume")} onCancel={() => log("cancel")} />
        <MeterRow label="Graphics memory" used={9} total={12} format={(n) => `${n} GB`} tone="warn" hint="Other programs hold 3 GB." />
        <LinkRow text="Quiet hours are set in" linkLabel="Watchers" section="watchers" />
        <p data-testid="section">{section}</p>
      </GroupCard>
    </>
  );
}
