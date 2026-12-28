// What the pages of Settings -> Calendar share: the connection (read when a page opens and after every calendarChanged event),
// the settings, and one way to run an action and to save.
import { useEffect, useRef, useState } from "react";
import { events } from "../../events";
import { useStore } from "../../store";
import { useLoad } from "../useLoad";
import { useSettingPatch } from "../useSettingPatch";
import { calendarApi, type CalendarSettings } from "./api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useCalendar() {
  const settings = useStore().state?.settings;
  const { save, report, busy } = useSettingPatch();
  const load = useLoad(() => calendarApi.view(), []);
  const reload = useRef(load.reload);
  useEffect(() => {
    reload.current = load.reload;
  });
  useEffect(() => {
    const off = events.on((ev) => {
      if (ev.type === "calendarChanged") reload.current();
    });
    return () => {
      off();
    };
  }, []);
  const [working, setWorking] = useState(false);
  const calendar: CalendarSettings = settings?.calendar ?? {};

  /** One action of the page: its result goes to the header, a failure too. */
  const act = async <T,>(what: string, run: () => Promise<T>, done?: string): Promise<T | undefined> => {
    setWorking(true);
    try {
      const out = await run();
      if (done) report(done);
      return out;
    } catch (e) {
      report(`${what} failed: ${reason(e)}`, true);
      return undefined;
    } finally {
      setWorking(false);
    }
  };
  const refresh = async () => load.reload();
  const saveCalendar = async (patch: CalendarSettings) => {
    await save("calendar", patch);
    await refresh();
  };

  return { settings, calendar, load, view: load.data, working: working || busy, act, refresh, save, saveCalendar };
}
