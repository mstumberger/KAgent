// The PDFs waiting in the composer (ocr.md section 12.8): a chip with the name and size and a remove button each.
import type { DocItem } from "../documents";
import Icon from "./Icon";
import "./images.css";

export function sizeLabel(bytes: number): string {
  return bytes >= 1024 * 1024 ? `${(bytes / (1024 * 1024)).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

export default function DocChips({ items, onRemove }: { items: DocItem[]; onRemove: (key: string) => void }) {
  if (items.length === 0) return null;
  return (
    <ul className="docs-list" aria-label="PDFs to send">
      {items.map((d) => (
        <li key={d.key} className={`docs-chip${d.id ? "" : " busy"}`} data-name={d.name}>
          <Icon name="file" size={14} />
          <span className="docs-name">{d.name}</span>
          <span className="docs-size">{sizeLabel(d.bytes)}</span>
          <button type="button" className="docs-remove" aria-label={`Remove ${d.name}`} title="Remove" onClick={() => onRemove(d.key)}>
            <Icon name="close" size={12} />
          </button>
        </li>
      ))}
    </ul>
  );
}
