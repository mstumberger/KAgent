// "Test all" of a provider (models.md section 17.4): its enabled chat models, one after another, never in parallel (free tiers limit
// requests per minute). It says how many requests it will make before it starts, can be stopped, and ends with one summary toast.
import { useEffect, useRef, useState } from "react";
import { type ProviderView } from "../../../api";
import { Confirm } from "../../ui";
import { summarize, testable, testModel } from "./modelTest";

export default function TestAll({ p, busy, reload }: { p: ProviderView; busy: boolean; reload: () => void }) {
  const targets = testable(p);
  const [ask, setAsk] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number; stopping: boolean } | null>(null);
  const stop = useRef(false);
  // Leaving the page stops it after the request that is running.
  useEffect(() => {
    stop.current = false;
    return () => {
      stop.current = true;
    };
  }, []);

  const go = async () => {
    const list = testable(p);
    stop.current = false;
    let connected = 0;
    let failed = 0;
    setProgress({ done: 0, total: list.length, stopping: false });
    for (const m of list) {
      if (stop.current) break;
      const r = await testModel(p, m.id);
      if (r.ok) connected++;
      else failed++;
      setProgress({ done: connected + failed, total: list.length, stopping: stop.current });
    }
    summarize(p, connected, failed, list.length - connected - failed);
    setProgress(null);
    reload();
  };

  if (progress) {
    return (
      <button
        className="pv-mini pv-testall"
        disabled={progress.stopping}
        onClick={() => {
          stop.current = true;
          setProgress({ ...progress, stopping: true });
        }}
      >
        <span className="spinner" aria-hidden="true" />
        {progress.stopping ? "Stopping" : `Stop (${progress.done} of ${progress.total})`}
      </button>
    );
  }
  const n = targets.length;
  return (
    <>
      <button className="pv-mini pv-testall" disabled={busy || n === 0} title="Test every enabled chat model, one after another" onClick={() => setAsk(true)}>
        Test all
      </button>
      {ask && (
        <Confirm
          title={`Test all of ${p.name}?`}
          body={`Test all makes ${n} request${n === 1 ? "" : "s"} with your key, one after another. Stop ends it after the running one.`}
          confirmLabel="Test all"
          onCancel={() => setAsk(false)}
          onConfirm={() => {
            setAsk(false);
            void go();
          }}
        />
      )}
    </>
  );
}
