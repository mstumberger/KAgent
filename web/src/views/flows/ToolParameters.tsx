// What the chosen tool takes, from its schema (flow-canvas.md section 13): a help beside the JSON of its arguments. The words are
// the tool's own and shown as text.
import type { ToolInfo } from "./flowApi";

export default function ToolParameters({ tool, args }: { tool: ToolInfo; args: unknown }) {
  const required = tool.schema.required ?? [];
  const given = typeof args === "object" && args !== null ? args : {};
  const missing = required.filter((r) => !Object.hasOwn(given, r));
  return (
    <div className="fl-params">
      <span className="hint">{tool.description}</span>
      <ul aria-label={`Parameters of ${tool.name}`}>
        {Object.entries(tool.schema.properties ?? {}).map(([name, p]) => (
          <li key={name} data-param={name}>
            <code>{name}</code> {[p.type].flat().filter(Boolean).join(" or ")}
            {required.includes(name) ? ", required" : ""}
            {p.description ? `: ${p.description}` : ""}
          </li>
        ))}
      </ul>
      {missing.length > 0 && <span className="ui-inline-bad">Missing: {missing.join(", ")}.</span>}
    </div>
  );
}
