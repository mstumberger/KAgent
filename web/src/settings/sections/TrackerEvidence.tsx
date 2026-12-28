// Settings -> Time tracker -> Evidence (time-tracker.md section 11.5).
import Evidence from "../tracker/Evidence";
import type { SectionProps } from "../registry";
import TrackerOff from "../tracker/Off";
import { SectionPage } from "../ui";
import "../tracker/tracker.css";

export default function TrackerEvidence({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <TrackerOff />
      <Evidence />
    </SectionPage>
  );
}
