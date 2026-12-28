// One action of a page: a failure goes to the header, then the page's reads are read again.
import { useState } from "react";
import { useSettingPatch } from "../useSettingPatch";

export function useAct(reload: () => void) {
  const { report } = useSettingPatch();
  const [busy, setBusy] = useState(false);
  const act = async (what: string, run: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await run();
      if (done) report(done);
    } catch (e) {
      report(`${what} failed: ${e instanceof Error ? e.message : String(e)}`, true);
    } finally {
      setBusy(false);
      reload();
    }
  };
  return { busy, act };
}
