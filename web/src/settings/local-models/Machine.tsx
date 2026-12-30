// Card 1 of the Local models page (local-models.md sections 4 and 8): every graphics card with its
// memory, their total, RAM and the offload switch.
import FreeButton from "../../resources/FreeButton";
import StatusCard from "../parts/StatusCard";
import { Row, Toggle } from "../ui";
import { cardsOf, size, type Gpu, type LocalModelsView } from "./api";

function Card({ gpu }: { gpu: Gpu }) {
  const used = Math.max(0, gpu.vramTotalMb - gpu.vramFreeMb);
  const pct = (mb: number) => (gpu.vramTotalMb > 0 ? Math.min(100, (mb / gpu.vramTotalMb) * 100) : 0);
  return (
    <div className="lm-gpu" data-card={gpu.name}>
      <span className="lm-gpu-name">{gpu.name}</span>
      <div className="lm-bar" role="img" aria-label={`${size(gpu.vramFreeMb)} free of ${size(gpu.vramTotalMb)}, ${size(used)} used by other programs`}>
        <span className="lm-bar-used" style={{ width: `${pct(used)}%` }} />
        <span className="lm-bar-free" style={{ width: `${pct(gpu.vramFreeMb)}%` }} />
      </div>
      <span className="hint">
        {size(gpu.vramFreeMb)} free of {size(gpu.vramTotalMb)}
        {used > 0 && ` (${size(used)} used by other programs)`}
      </span>
    </div>
  );
}

export default function Machine({ view, offload, onOffload }: { view: LocalModelsView; offload: boolean; onOffload: (on: boolean) => void }) {
  const cards = cardsOf(view);
  const state = cards.length > 0 ? { label: cards.length > 1 ? `${cards.length} graphics cards` : "1 graphics card", tone: "ok" as const } : { label: "No graphics card", tone: "warn" as const };
  return (
    <StatusCard title="This machine" state={state} text="What the models are judged against.">
      <Row label={cards.length > 1 ? `Graphics cards (${cards.length})` : "Graphics card"} hint={cards[0] ? `Read with ${cards[0].source}.` : undefined} stacked={cards.length > 1}>
        {cards.length > 0 ? (
          <div className="lm-gpus">
            {cards.map((g, i) => (
              <Card key={`${g.name}-${i}`} gpu={g} />
            ))}
            {cards.length > 1 && (
              <span className="hint lm-sum">
                All cards together: {size(view.vramSumMb ?? cards.reduce((n, g) => n + g.vramTotalMb, 0))}. A model too big for one can be split across them.
              </span>
            )}
          </div>
        ) : (
          <span className="lm-nogpu">No graphics card found: models run on the processor and are slow.</span>
        )}
      </Row>
      <Row label="Memory (RAM)" hint={view.ramFreeMb ? `${size(view.ramFreeMb)} free now` : undefined}>
        <span>{size(view.ramTotalMb)}</span>
      </Row>
      {cards.length > 0 && (
        <Row label="Offload to RAM" hint="Let any model use system RAM for what the cards cannot hold. Slower; mainly useful for models with few active parameters. Always allowed for those.">
          <Toggle checked={offload} onChange={onOffload} label="Offload" />
        </Row>
      )}
      <Row label="Held by models" hint="Unload the models that are idle and give their graphics memory, RAM and swap back.">
        <FreeButton />
      </Row>
    </StatusCard>
  );
}
