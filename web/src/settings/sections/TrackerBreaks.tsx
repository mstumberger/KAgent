// Settings -> Time tracker -> Tickets and breaks (time-tracker.md sections 5 to 7).
import Breaks from "../tracker/Breaks";
import { Current, Switching } from "../tracker/Tickets";
import type { SectionProps } from "../registry";
import TrackerOff from "../tracker/Off";
import { SectionPage } from "../ui";
import "../tracker/tracker.css";

export default function TrackerBreaks({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <TrackerOff />
      <Current />
      <Switching />
      <Breaks />
    </SectionPage>
  );
}
