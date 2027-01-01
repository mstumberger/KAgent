// A line the owner has to put somewhere else, with Copy. The text is data: drawn as text, never as a link.
import { useSettingPatch } from "../useSettingPatch";

export default function CopyLine({ label, text }: { label: string; text: string }) {
  const { report } = useSettingPatch();
  const copy = () => {
    if (!navigator.clipboard) return report("Copy failed: select the line and copy it by hand", true);
    navigator.clipboard.writeText(text).then(
      () => report("Copied"),
      () => report("Copy failed: select the line and copy it by hand", true),
    );
  };
  return (
    <div className="sc-copy">
      <span className="hint">{label}</span>
      <div className="sc-copy-line">
        <code>{text}</code>
        <button type="button" aria-label={`Copy: ${label}`} onClick={copy}>
          Copy
        </button>
      </div>
    </div>
  );
}
