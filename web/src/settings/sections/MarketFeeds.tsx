// Settings -> Markets -> News and prices (markets.md sections 4 and 5): the feeds that are read and where the prices come from.
import { useStore } from "../../store";
import { Feeds, Prices } from "../markets/Feeds";
import MarketsOff from "../markets/Off";
import { useMarketState } from "../markets/useMarketState";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import "../../views/markets/markets.css";

export default function MarketFeeds({ title, description }: SectionProps) {
  const cfg = useStore().state?.settings?.markets ?? {};
  const load = useMarketState();
  return (
    <SectionPage title={title} description={description} wide>
      <MarketsOff />
      <Feeds load={load} disabled={cfg.feeds?.disabled ?? []} custom={cfg.feeds?.custom ?? []} />
      <Prices load={load} />
    </SectionPage>
  );
}
