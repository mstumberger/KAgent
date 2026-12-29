// Settings -> Markets (markets.md sections 2 and 10): the one place market watch can be switched on, the watchlist and the currency of a total.
// Its other cards are the sub-pages MarketFeeds.tsx and MarketAlerts.tsx.
import { useStore } from "../../store";
import { Currency } from "../markets/Delivery";
import Watchlist from "../markets/Watchlist";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import "../../views/markets/markets.css";

export default function Markets({ title, description }: SectionProps) {
  const cfg = useStore().state?.settings?.markets ?? {};
  const { save } = useSettingPatch();
  const on = cfg.enabled ?? false;
  return (
    <SectionPage title={title} description={description} wide>
      <GroupCard title="Market watch" description="Off until you switch it on, here, and only here. Nothing is read or fetched while it is off.">
        <Row label="Watch my markets" hint="Reads news feeds and public prices for your watchlist, tells you what moved and why. The Markets tab of Alerts shows it.">
          <Toggle title="Watch my markets" checked={on} onChange={(enabled) => void save("markets", { enabled })} />
        </Row>
        <ul className="mkset-boundary hint" data-testid="boundary">
          <li>KAgent places no orders and holds no key that can trade or withdraw. There is no field for one.</li>
          <li>It predicts no prices. It reports facts with their sources, measured numbers and the rule that decided.</li>
          <li>Every alert and answer ends with what it is based on and Not advice.</li>
          <li>Nothing wakes you at night by default: quiet hours hold every alert.</li>
        </ul>
      </GroupCard>
      <Watchlist on={on} />
      <Currency />
    </SectionPage>
  );
}
