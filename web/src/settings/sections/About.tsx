// About (brand.md section 5): the mark and the wordmark in the si skin, the name in the
// KAgent skin. The mark is one drawing, so the light form stands it on an Ink tile.
import { useSyncExternalStore } from "react";
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import SiMark from "../../brand/SiMark";
import { readAppliedSkin, subscribeAppliedSkin } from "../../skin";
import { showView, useStore } from "../../store";

/** The guide lives in the repository (docs/GUIDE.md); the page is the one on the main line. */
const GUIDE_URL = "https://github.com/mstumberger/KAgent/blob/master/docs/GUIDE.md";

export default function About({ title, description }: SectionProps) {
  const skin = useSyncExternalStore(subscribeAppliedSkin, readAppliedSkin, readAppliedSkin);
  const installed = useStore().state?.whatsNew;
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
      <GroupCard title="User guide" description="What KAgent does and how to use it, by task.">
        <p className="hint">
          <a href={GUIDE_URL} target="_blank" rel="noopener noreferrer">
            Open the user guide
          </a>
          . To hear what changed in this version, ask KAgent "what is new".
        </p>
      </GroupCard>
      <GroupCard title="What's new" description="The features of this version, with the steps to try each one.">
        <p className="hint">
          <a
            href="/settings/whats-new"
            data-whats-new-link
            onClick={(e) => {
              e.preventDefault();
              showView("settings", "whats-new");
            }}
          >
            {installed ? `What's new in ${installed}` : "What's new"}
          </a>
        </p>
      </GroupCard>
    </SectionPage>
  );
}
