// "This is set in ..." with a link to that settings page (ui-settings.md section 4).
import { setSection } from "../../store";
import "./parts.css";

export default function LinkRow({ text, linkLabel, section }: { text: string; linkLabel: string; section: string }) {
  return (
    <p className="ui-link-row">
      <span>{text}</span>
      <a
        href={`/settings/${section}`}
        onClick={(e) => {
          // A click with a key held is the browser's (a new tab).
          if (e.ctrlKey || e.metaKey || e.shiftKey) return;
          e.preventDefault();
          setSection(section);
        }}
      >
        {linkLabel}
      </a>
    </p>
  );
}
