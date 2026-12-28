// Settings -> Markets -> Alerts (markets.md sections 5 to 8): what makes an event, how urgent it is, how you are told and who reads headlines.
import { useStore } from "../../store";
import { DEFAULT_RULES } from "../markets/defaults";
import { Classifier, Delivery, Thresholds } from "../markets/Delivery";
import MarketsOff from "../markets/Off";
import Rules from "../markets/Rules";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import "../../views/markets/markets.css";

export default function MarketAlerts({ title, description }: SectionProps) {
  const cfg = useStore().state?.settings?.markets ?? {};
  return (
    <SectionPage title={title} description={description} wide>
      <MarketsOff />
      <Thresholds />
      <Rules rules={cfg.rules ?? DEFAULT_RULES} />
      <Delivery />
      <Classifier />
    </SectionPage>
  );
}
