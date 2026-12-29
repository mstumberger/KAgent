// Desktop -> Window: which program shows KAgent's window.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import WindowCard from "../window/Card";

export default function WindowHostPage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <WindowCard />
    </SectionPage>
  );
}
