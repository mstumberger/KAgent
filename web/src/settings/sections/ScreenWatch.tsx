// Desktop -> Screen watch.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import ScreenWatchCard from "../screen-watch/Card";

export default function ScreenWatchPage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <ScreenWatchCard />
    </SectionPage>
  );
}
