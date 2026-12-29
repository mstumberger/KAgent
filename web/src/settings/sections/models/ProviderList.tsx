// The owner's providers (models.md section 7.1): a row each, in their order; a drag reorders them and the name opens one.
import type { ProviderView } from "../../../api";
import { UsageBar } from "../../../components/UsageCard";
import { usageOf, useUsage } from "../../../usage";
import { useDragList } from "../../dragList";
import ItemList from "../../parts/ItemList";
import ItemRow from "../../parts/ItemRow";
import { Badge } from "../../ui";
import { Logo } from "./Catalog";
import { isNotUsed } from "./present";
import { statusOf, STATUS_LABEL, STATUS_TONE } from "./shared";

export default function ProviderList({
  providers,
  busy,
  switching,
  onOpen,
  onEnabled,
  onReorder,
}: {
  providers: ProviderView[];
  busy: boolean;
  /** The providers whose switch waits for its answer. */
  switching: string[];
  onOpen: (id: string) => void;
  onEnabled: (id: string, enabled: boolean) => void;
  onReorder: (order: string[]) => void;
}) {
  const usage = useUsage();
  const drag = useDragList(
    () => providers.map((p) => p.id),
    onReorder,
  );
  return (
    <div className="pv-providers">
      <ItemList label="Providers">
        {providers.map((p) => {
          const st = statusOf(p);
          const models = p.models.filter((m) => !isNotUsed(m));
          return (
            <ItemRow
              key={p.id}
              name={p.name}
              onOpen={() => onOpen(p.id)}
              grip={providers.length > 1 ? { drag, id: p.id } : undefined}
              lead={<Logo name={p.name} />}
              switch={{ checked: p.enabled, label: `${p.name} enabled`, disabled: busy || switching.includes(p.id), onChange: (v) => onEnabled(p.id, v) }}
              badges={<Badge tone={STATUS_TONE[st]}>{STATUS_LABEL[st]}</Badge>}
              info={`${models.filter((m) => m.enabled).length} of ${models.length} models on`}
              state={<UsageBar limit={usageOf(usage, p.id)?.tightest ?? p.tightestLimit} />}
            />
          );
        })}
      </ItemList>
    </div>
  );
}
