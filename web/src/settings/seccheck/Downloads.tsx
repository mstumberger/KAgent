// The four downloads of a finding or of a target's report. The files stay on this machine: nothing is sent anywhere else.
import { useState } from "react";
import { why } from "./api";
import { download } from "./download";

const FORMATS = [
  ["md", "Markdown"],
  ["json", "JSON"],
  ["csv", "CSV"],
  ["zip", "Zip"],
] as const;

export default function Downloads({ of, id, label }: { of: "findings" | "targets"; id: string; label: string }) {
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null);
  const get = (format: string) => {
    setSaid(null);
    download(`/api/seccheck/${of}/${encodeURIComponent(id)}/export?format=${format}`).then(
      (name) => setSaid({ text: `Downloaded ${name}`, bad: false }),
      (e: unknown) => setSaid({ text: why(e), bad: true }),
    );
  };
  return (
    <div className="sc-actions sc-downloads" role="group" aria-label={label}>
      <span className="hint">{label}:</span>
      {FORMATS.map(([format, name]) => (
        <button key={format} type="button" aria-label={`${label} as ${name}`} onClick={() => get(format)}>
          {name}
        </button>
      ))}
      {said && (
        <span className={said.bad ? "ui-inline-bad" : "hint"} role={said.bad ? "alert" : "status"}>
          {said.text}
        </span>
      )}
    </div>
  );
}
