// What the pages of Settings -> Telegram share: the status of the bot (read when a page opens and after every telegramStatus
// event, bots.md section 6) and one way to save a change.
import { useEffect, useRef } from "react";
import { events } from "../../events";
import { applySettings, useStore } from "../../store";
import { useLoad } from "../useLoad";
import { useSettingPatch } from "../useSettingPatch";
import { telegramApi, type TelegramSettings } from "./api";

export const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useTelegram() {
  const settings = useStore().state?.settings;
  const { report } = useSettingPatch();
  const load = useLoad(() => telegramApi.status(), []);
  const reload = useRef(load.reload);
  useEffect(() => {
    reload.current = load.reload;
  });
  useEffect(() => {
    const off = events.on((ev) => {
      if (ev.type === "telegramStatus") reload.current();
    });
    return () => {
      off();
    };
  }, []);
  const telegram = settings?.telegram ?? {};

  /** One change of the settings: one PUT /api/telegram; the daemon then tells every UI. */
  const save = async (patch: TelegramSettings) => {
    try {
      await telegramApi.save(patch);
      load.reload();
      // The same settings the daemon announces next, for while the event stream is down.
      if (settings) applySettings({ ...settings, telegram: { ...telegram, ...patch } });
      report("Saved");
    } catch (e) {
      report(`Not saved: ${reason(e)}`, true);
    }
  };

  return { settings, telegram, load, status: load.data, save };
}
