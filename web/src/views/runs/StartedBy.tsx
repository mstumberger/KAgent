// "Started by trigger <name>" on a run's Overview, with the event as text (triggers.md section 8).
import { useEffect, useState } from "react";
import EventText from "../../settings/workflows/EventText";
import { triggersApi } from "../../settings/workflows/triggersApi";
import type { Run } from "./api";

export default function StartedBy({ run }: { run: Run }) {
  const id = run.trigger?.id;
  const [name, setName] = useState("");
  useEffect(() => {
    if (!id) return;
    let open = true;
    triggersApi.list().then(
      (l) => {
        if (open) setName(l.triggers.find((t) => t.id === id)?.name ?? `${id} (deleted)`);
      },
      () => {
        if (open) setName(id);
      },
    );
    return () => {
      open = false;
    };
  }, [id]);
  if (!run.event) return null;
  return (
    <section className="rn-started-by" aria-label="The event of this run">
      <h3>Event</h3>
      <p className="hint">{id ? `Started by trigger ${name}.` : "Started again from a run of a trigger."} The workers read this as data from outside.</p>
      <EventText event={run.event} />
    </section>
  );
}
