// Settings -> Models -> Text from images (ocr.md section 10.4, ui-settings.md section 30).
import OcrCard from "../ocr/OcrCard";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import "../local-models/local-models.css";

export default function Ocr({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <OcrCard />
    </SectionPage>
  );
}
