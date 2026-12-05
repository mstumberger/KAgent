// The menu of the settings pages (ui-settings.md section 22): drawn in the sidebar while Settings is open, in place of the list.
import Icon from "../components/Icon";
import { setSection, useStore } from "../store";
import { GROUPS, SECTIONS, currentSection } from "./registry";
import "./settings-shell.css";

export default function SettingsMenu() {
  const s = useStore();
  const section = currentSection(s.settingsSection);
  const groups = GROUPS.filter((g) => SECTIONS.some((x) => x.group === g));
  return (
    <nav className="settings-nav" aria-label="Settings sections">
      {groups.map((g) => (
        <div className="settings-nav-group" key={g}>
          <div className="settings-nav-heading">{g}</div>
          {SECTIONS.filter((x) => x.group === g).map((x) => (
            <button
              key={x.id}
              type="button"
              className={`settings-nav-item${x.id === section.id ? " active" : ""}`}
              aria-current={x.id === section.id ? "page" : undefined}
              title={x.keywords.join(", ")}
              onClick={() => setSection(x.id)}
            >
              <Icon name={x.icon} size={15} />
              <span>{x.title}</span>
            </button>
          ))}
        </div>
      ))}
    </nav>
  );
}
