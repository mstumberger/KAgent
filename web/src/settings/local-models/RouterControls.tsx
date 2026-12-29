// The controls of KAgent's own router (local-models.md section 13.7a): start, stop, restart, free every model's memory, how long an
// unused model stays loaded, and whether the router starts with KAgent.
import { useState, type FormEvent } from "react";
import NumberField from "../form/NumberField";
import { saveSettings, useSettingPatch } from "../useSettingPatch";
import { Confirm, GroupCard, Row, Toggle } from "../ui";
import "./services.css";

import { routerApi, type RouterView } from "./library-api";

export interface ModelsSettings {
  idleMinutes?: number;
  routerAtStart?: boolean;
}

const held = (r: RouterView) => r.models.filter((m) => m.status === "loaded" || m.status === "sleeping" || m.status === "loading");

export default function RouterControls({ router, settings, busy, act }: { router: RouterView; settings: ModelsSettings; busy: boolean; act: (what: string, run: () => Promise<unknown>, done?: string) => Promise<void> }) {
  const { report } = useSettingPatch();
  const [stopping, setStopping] = useState(false);
  const saved = settings.idleMinutes ?? 10;
  const [idle, setIdle] = useState(String(saved));
  const minutes = Number(idle);
  const wrong = !Number.isInteger(minutes) || minutes < 1 || minutes > 240 ? "must be between 1 and 240" : undefined;
  const runs = router.state === "running" || router.state === "starting";
  const inMemory = held(router);

  const free = () =>
    act("Free memory", async () => {
      const r = await routerApi.free();
      if (r.failed.length > 0) throw new Error(r.failed.map((f) => `${f.id}: ${f.why}`).join("; "));
      report(r.unloaded.length > 0 ? `Out of memory: ${r.unloaded.join(", ")}` : "No model was in memory");
    });
  const restart = () =>
    act("Restart", async () => {
      const r = await routerApi.restart();
      report(r.waiting ? "It restarts when the request that runs now has ended" : "The router was restarted");
    });
  const save = (e: FormEvent) => {
    e.preventDefault();
    if (!wrong) void saveSettings("models", { idleMinutes: minutes });
  };

  return (
    <GroupCard title="Router service">
      <p className="hint" data-in-memory={inMemory.length}>
        {inMemory.length > 0 ? `In memory: ${inMemory.map((m) => m.id).join(", ")}` : "No model is in memory."}
      </p>
      <div className="lm-actions lm-router-actions">
        {!runs && (
          <button type="button" className="primary" disabled={busy} onClick={() => void act("Start", routerApi.start, "The router runs")}>
            Start
          </button>
        )}
        {runs && (
          <>
            <button type="button" disabled={busy || inMemory.length === 0} title="Unloads every model; the router keeps running" onClick={() => void free()}>
              Free memory
            </button>
            <button type="button" disabled={busy} onClick={() => void restart()}>
              Restart
            </button>
            <button type="button" disabled={busy} onClick={() => setStopping(true)}>
              Stop
            </button>
          </>
        )}
      </div>
      <Row label="Free an unused model's memory after" hint="1 to 240 minutes. A new time counts from the router's next start.">
        <form className="lm-actions" onSubmit={save}>
          <NumberField value={idle} lo={1} hi={240} unit="min" problem={wrong} onChange={setIdle} />
          <button type="submit" disabled={busy || !!wrong || minutes === saved}>
            Save
          </button>
        </form>
      </Row>
      <Row label="Start the router with KAgent" hint="Off: it starts at the first request to a local model.">
        <Toggle checked={settings.routerAtStart ?? false} onChange={(on) => void saveSettings("models", { routerAtStart: on })} />
      </Row>
      {stopping && (
        <Confirm
          title="Stop the router?"
          body="Every local model of it leaves memory, and an answer that is being written now is cut off. The next request to a local model starts the router again."
          confirmLabel="Stop"
          onCancel={() => setStopping(false)}
          onConfirm={() => {
            setStopping(false);
            void act("Stop", () => routerApi.stop(true), "The router is stopped");
          }}
        />
      )}
    </GroupCard>
  );
}
