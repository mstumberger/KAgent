// The line on a sub-page while market watch is off (ui-settings.md section 20): the switch is on the first page.
import { useStore } from "../../store";
import LinkRow from "../parts/LinkRow";

export default function MarketsOff() {
  const on = useStore().state?.settings?.markets?.enabled ?? false;
  if (on) return null;
  return <LinkRow text="Market watch is off: nothing is read or fetched." linkLabel="Switch it on in Markets" section="markets" />;
}
