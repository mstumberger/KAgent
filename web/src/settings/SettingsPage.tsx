// The settings screen (ui-settings.md sections 2 and 22): the open page. Its menu is in the sidebar
// (SettingsMenu.tsx); below 900 px a select at the top of the page also names the sections.
import { useEffect } from "react";
import Dropdown from "./Dropdown";
import { setSection, useStore } from "../store";
import { REMEMBERED, SECTIONS, currentSection } from "./registry";
import { fullName, parentOf } from "./tree";
import { ParentTitle } from "./parts/parentTitle";
import "./controls.css";
import "./settings.css";

export default function SettingsPage() {
  const s = useStore();
  const section = currentSection(s.settingsSection);
  const Page = section.component;

  // The page used last is the one a plain `#view=settings` opens next time.
  useEffect(() => {
    localStorage.setItem(REMEMBERED, section.id);
  }, [section.id]);
  // A plain `/settings` is the page used last: the address is filled in (a replace, not a new entry).
  useEffect(() => {
    if (!s.settingsSection) setSection(section.id);
  }, [s.settingsSection, section.id]);

  return (
    <div className="settings" data-section={section.id}>
      <Dropdown
        className="settings-jump"
        ariaLabel="Settings section"
        value={section.id}
        options={SECTIONS.map((x) => ({ value: x.id, label: fullName(x) }))}
        onChange={setSection}
      />
      <section className="settings-detail">
        <ParentTitle value={parentOf(section)?.title ?? null}>
          {s.state ? <Page key={section.id} title={section.title} description={section.description} /> : <div className="page">loading...</div>}
        </ParentTitle>
      </section>
    </div>
  );
}
