// Coding agents -> Review and research: machine research (coders.md section 14) and the session review (factory.md section 9.6).
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import ResearchCard from "../coders/ResearchCard";
import ReviewCard from "../coders/ReviewCard";
import "../coders/coders.css";

export default function CoderReview({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <ResearchCard />
      <ReviewCard />
    </SectionPage>
  );
}
