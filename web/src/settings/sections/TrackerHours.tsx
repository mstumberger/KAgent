// Settings -> Time tracker -> Work hours (time-tracker.md section 4): when time is recorded and what counts as work.
import { Hours, Scope } from "../tracker/Scope";
import type { SectionProps } from "../registry";
import TrackerOff from "../tracker/Off";
import { SectionPage } from "../ui";
import "../tracker/tracker.css";

export default function TrackerHours({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <TrackerOff />
      <Hours />
      <Scope />
    </SectionPage>
  );
}
