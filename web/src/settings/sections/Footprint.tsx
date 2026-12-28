// Desktop -> Storage and power: every key of settings.footprint.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import FootprintCards from "../footprint/Card";

export default function FootprintPage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <FootprintCards />
    </SectionPage>
  );
}
