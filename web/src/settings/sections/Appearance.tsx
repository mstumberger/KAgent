// Appearance: the theme and the skin. Both live in this browser (localStorage), not in the daemon.
// Auto follows the system's light or dark setting (theme.ts); the skin is System Interface or KAgent (skin.ts).
import { useSyncExternalStore } from "react";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage } from "../ui";
import { readApplied, requestPref, subscribeApplied, type ThemePref } from "../../theme";
import { readAppliedSkin, requestSkin, subscribeAppliedSkin, type Skin } from "../../skin";

const CHOICES: { pref: ThemePref; label: string }[] = [
  { pref: "auto", label: "Auto" },
  { pref: "dark", label: "Dark" },
  { pref: "light", label: "Light" },
];

const SKINS: { skin: Skin; label: string }[] = [
  { skin: "si", label: "System Interface" },
  { skin: "kagent", label: "KAgent" },
];

export default function Appearance({ title, description }: SectionProps) {
  // App owns the theme and the skin: the sidebar's switch, the `ui` tool and this page go through
  // its `kagent-theme` and `kagent-skin` events.
  const pref = useSyncExternalStore(subscribeApplied, readApplied, readApplied);
  const skin = useSyncExternalStore(subscribeAppliedSkin, readAppliedSkin, readAppliedSkin);
  const pick = requestPref;
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Theme" description="The colours of every KAgent window. The button at the foot of the sidebar goes through light, dark and auto.">
        <Row label="Theme" hint="Auto follows the light or dark setting of your system. Dark for low light, light for bright rooms.">
          <div className="row" role="group" aria-label="Theme">
            {CHOICES.map((c) => (
              <button key={c.pref} className={c.pref === pref ? "primary" : ""} aria-pressed={c.pref === pref} onClick={() => pick(c.pref)}>
                {c.label}
              </button>
            ))}
          </div>
        </Row>
        <Row label="Colours" hint="System Interface is the brand: Ink, Signal and Nunito, in a dark and a light form. KAgent is the look before v0.0.3.">
          <div className="row" role="group" aria-label="Colours">
            {SKINS.map((c) => (
              <button key={c.skin} className={c.skin === skin ? "primary" : ""} aria-pressed={c.skin === skin} onClick={() => requestSkin(c.skin)}>
                {c.label}
              </button>
            ))}
          </div>
        </Row>
      </GroupCard>
    </SectionPage>
  );
}
