// Settings -> Usage (usage.md section 13): the page is in `settings/usage/`.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import UsagePage from "../usage/UsagePage";

export default function Usage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description} wide>
      <UsagePage />
    </SectionPage>
  );
}
