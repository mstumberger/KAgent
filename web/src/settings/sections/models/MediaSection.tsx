// Models -> Media and recipes (ui-settings.md section 29): both cards read what they show themselves.
import type { SectionProps } from "../../registry";
import { SectionPage } from "../../ui";
import MediaCard from "./MediaCard";
import RecipesCard from "./RecipesCard";

export default function MediaSection({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <MediaCard />
      <RecipesCard />
    </SectionPage>
  );
}
