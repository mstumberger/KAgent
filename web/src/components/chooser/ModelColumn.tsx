// The right column of the chooser: the models of the active provider (chooser.md section 3).
import Icon from "../Icon";
import { entryLabel } from "../../routes";
import { warnsTag } from "../../settings/sections/models/present";
import { contextLabel, modelLabel, priceLabel, type ChooserModel } from "./data";

interface Props {
  models: ChooserModel[];
  /** The ref that is chosen now. */
  value: string | null;
  cursor: number;
  /** The keyboard cursor is in this column. */
  focused: boolean;
  /** Shows the provider on each row (the Recent list mixes providers). */
  withProvider: boolean;
  rowId: (m: ChooserModel) => string;
  onHover: (index: number) => void;
  onPick: (ref: string) => void;
}

export default function ModelColumn({ models, value, cursor, focused, withProvider, rowId, onHover, onPick }: Props) {
  if (models.length === 0) return <div className="mc-models mc-empty">No model matches.</div>;
  return (
    <div className="mc-models" role="listbox" aria-label="Models">
      {models.map((m, i) => {
        const levels = m.config.reasoningLevels;
        return (
          <div
            key={m.ref}
            id={rowId(m)}
            role="option"
            aria-selected={m.ref === value}
            data-ref={m.ref}
            aria-disabled={m.locked || undefined}
            title={m.locked ? m.lockedReason : undefined}
            className={`pop-item mc-model${i === cursor && focused ? " cursor" : ""}${i === cursor ? " at" : ""}${m.locked ? " locked" : ""}`}
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => onHover(i)}
            onClick={() => onPick(m.ref)}
          >
            <span className="mc-mname pop-text">
              {modelLabel(m)}
              {withProvider && <span className="pop-hint mc-from"> {m.providerName}</span>}
            </span>
            {m.route && (
              <span className="mc-route" data-entries={m.route.entries.length} title={m.route.entries.map(entryLabel).join(" > ")}>
                {m.route.entries.map(entryLabel).join(" > ")}
              </span>
            )}
            {m.decision && <span className="mc-tag" title="Answers pick-one and yes-or-no questions; it never chats">Decision</span>}
            {!!m.tags?.length && (
              <span className="mc-tags" title={m.tags.join(", ")}>
                {m.tags.map((t) => (
                  <span key={t} className={`mc-tag${warnsTag(t) ? " warn" : ""}`}>
                    {t}
                  </span>
                ))}
              </span>
            )}
            {m.free && <span className="mc-tag free">free</span>}
            {m.locked && <span className="mc-lock">{m.lockedReason ?? "not available"}</span>}
            {!m.free && m.price && (
              <span className="mc-price" title="USD per million tokens, input / output">
                {priceLabel(m.price)}
              </span>
            )}
            {!m.route && m.config.supportsImage && (
              <span className="mm-image" title="Reads images">
                <Icon name="image" size={13} />
              </span>
            )}
            {levels.length > 0 && (
              <span className="mc-levels" title={`Effort: ${levels.join(", ")}`}>
                {levels.length === 1 ? levels[0] : `${levels.length} levels`}
              </span>
            )}
            {!m.route && (
              <span className="mc-ctx" title="Context window">
                {contextLabel(m.config.contextWindow)}
              </span>
            )}
            {m.ref === value && (
              <span className="pop-check">
                <Icon name="check" size={16} />
              </span>
            )}
          </div>
        );
      })}
    </div>
  );
}
