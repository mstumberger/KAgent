// About (brand.md section 5): the mark and the wordmark in the si skin, the name in the
// KAgent skin. The mark is one drawing, so the light form stands it on an Ink tile.
import { useSyncExternalStore } from "react";
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import SiMark from "../../brand/SiMark";
import { readAppliedSkin, subscribeAppliedSkin } from "../../skin";

export default function About({ title, description }: SectionProps) {
  const skin = useSyncExternalStore(subscribeAppliedSkin, readAppliedSkin, readAppliedSkin);
  return (
    <SectionPage title={title} description={description}>
      <GroupCard>
        {skin === "si" ? (
          <div className="about-brand">
            <SiMark size={64} className="about-mark" />
            <span className="about-wordmark">
              <b>SYSTEM</b> <span>INTERFACE</span>
            </span>
          </div>
        ) : (
          <div className="about-brand">
            <span className="about-wordmark">KAgent</span>
          </div>
        )}
      </GroupCard>
    </SectionPage>
  );
}
