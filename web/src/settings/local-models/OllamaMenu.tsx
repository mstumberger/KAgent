// The "..." menu of one model in Ollama: what it can be used for, Add to Models, Usage and Remove.
import { useRef, useState } from "react";
import Icon from "../../components/Icon";
import Menu, { type MenuItem } from "../../components/Menu";
import type { Recommended } from "./api";

export type UseSetting = "visionModel" | "fallbackModel" | "chatModel";

export interface OllamaActions {
  busy: boolean;
  use: (setting: UseSetting, ref: string) => void;
  addToModels: (id: string) => void;
  remove: (m: Recommended) => void;
  usage?: (ref: string) => void;
}

function itemsOf(m: Recommended | null, ref: string | null, actions: OllamaActions): MenuItem[] {
  const items: MenuItem[] = [];
  const choice = (setting: UseSetting, label: string) => {
    const on = m?.usedFor.includes(setting) ?? false;
    items.push({ id: setting, label: on ? `${label} (in use)` : label, checked: on, disabled: on || actions.busy });
  };
  if (m && !m.ref) items.push({ id: "add", label: "Add to Models", title: "Ollama has it, but Settings -> Models does not list it yet", disabled: actions.busy });
  if (m?.ref) {
    if (m.jobs.includes("vision")) choice("visionModel", "Use for vision");
    if (m.jobs.includes("chat")) choice("fallbackModel", "Use as fallback");
    if (m.jobs.includes("chat") && m.tools) choice("chatModel", "Use as Brain");
  }
  if (ref && actions.usage) items.push({ id: "usage", label: "Usage", icon: "chart" });
  if (m) {
    const inUse = m.usedFor.length > 0;
    items.push({
      id: "remove",
      label: "Remove",
      icon: "trash",
      danger: true,
      separated: items.length > 0,
      disabled: inUse || actions.busy,
      title: inUse ? "Set as something in Settings: choose another model for that first" : `Remove ${m.name} from this machine`,
    });
  }
  return items;
}

/** `m` is the model's entry on the shipped list, or null for one that is only in Ollama. */
export default function OllamaMenu({ name, m, modelRef, actions }: { name: string; m: Recommended | null; modelRef: string | null; actions: OllamaActions }) {
  const button = useRef<HTMLButtonElement>(null);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const items = itemsOf(m, modelRef, actions);
  if (items.length === 0) return null;
  const pick = (id: string) => {
    if (id === "remove" && m) actions.remove(m);
    else if (id === "add" && m) actions.addToModels(m.id);
    else if (id === "usage" && modelRef) actions.usage?.(modelRef);
    else if (modelRef) actions.use(id as UseSetting, modelRef);
  };
  return (
    <>
      <button
        ref={button}
        type="button"
        className="pv-mini pv-iconbtn lm-more-button"
        aria-label={`More for ${name}`}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        onClick={(e) => setAnchor(anchor ? null : e.currentTarget.getBoundingClientRect())}
      >
        <Icon name="more" size={14} />
      </button>
      {anchor && (
        <Menu
          items={items}
          anchor={anchor}
          label={`Actions for ${name}`}
          onClose={(restore) => {
            setAnchor(null);
            if (restore) button.current?.focus();
          }}
          onPick={pick}
        />
      )}
    </>
  );
}
