// The line on a sub-page while the tracker is off (ui-settings.md section 19): the switch is on the first page.
import { useStore } from "../../store";
import LinkRow from "../parts/LinkRow";

export default function TrackerOff() {
  const on = useStore().state?.settings?.tracker?.enabled ?? false;
  if (on) return null;
  return <LinkRow text="The time tracker is off: nothing is recorded." linkLabel="Switch it on in Time tracker" section="time-tracker" />;
}
