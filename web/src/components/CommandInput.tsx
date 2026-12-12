// The composer's input with the slash picker (skills.md section 6): while the text is one
// word that starts with `/`, the matching skills and built-in commands open above it.
import { useEffect, useId, useRef, useState, type ClipboardEvent, type KeyboardEvent } from "react";
import { imageFiles } from "../images";
import { pdfFiles } from "../documents";
import type { SkillView } from "../skillsApi";
import { matchSlash, slashItems, slashWord, type SlashItem } from "../commands";
import "./command.css";

interface Props {
  value: string;
  skills: SkillView[];
  onChange: (text: string) => void;
  /** A picked item, as `/<name>` and a space: ready for the request. */
  onPick: (text: string) => void;
  placeholder?: string;
  /** The slash picker stays shut while another menu (the model menu) is open. */
  suspend?: boolean;
  /** Images pasted into the input (Ctrl+V of a picture): the composer attaches them (vision.md section 1). */
  onImages?: (files: File[]) => void;
  /** PDFs pasted into the input: the composer attaches them (ocr.md section 12.8). */
  onDocs?: (files: File[]) => void;
}

export default function CommandInput({ value, skills, onChange, onPick, placeholder, suspend, onImages, onDocs }: Props) {
  const listId = useId();
  const box = useRef<HTMLTextAreaElement>(null);
  // The highlighted item of the word it was moved in: a new word starts at the top.
  const [cursor, setCursor] = useState<{ word: string; index: number }>({ word: "", index: 0 });
  // The word Escape closed the picker for; it stays closed until the word changes.
  const [dismissed, setDismissed] = useState<string | null>(null);
  const query = slashWord(value);
  const items = query === null ? [] : matchSlash(slashItems(skills), query);
  const active = cursor.word === query ? Math.min(cursor.index, Math.max(items.length - 1, 0)) : 0;
  const setActive = (index: number) => setCursor({ word: query ?? "", index });
  const open = !suspend && query !== null && dismissed !== query && items.length > 0;

  // The box grows with its text so a line made with Shift+Enter stays visible.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [value]);

  const pick = (item: SlashItem | undefined) => {
    if (item && !item.comesWith) onPick(`/${item.name} `);
  };

  const onPaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const pdfs = pdfFiles(e.clipboardData?.items);
    if (pdfs.length > 0 && onDocs) {
      e.preventDefault();
      onDocs(pdfs);
      return;
    }
    const files = imageFiles(e.clipboardData?.items);
    if (files.length === 0 || !onImages) return;
    // A picture is not text: the input keeps what it had.
    e.preventDefault();
    onImages(files);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (open) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setActive((active + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length);
      } else if (e.key === "Enter" || e.key === "Tab") {
        // Enter picks instead of sending; a second Enter sends.
        e.preventDefault();
        pick(items[active]);
      } else if (e.key === "Escape") {
        e.preventDefault();
        setDismissed(query);
      }
      return;
    }
    // Enter sends (the form does it, as with the Send button); Shift+Enter makes a new line.
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      e.currentTarget.form?.requestSubmit();
    }
  };

  return (
    <div className="cmd">
      <textarea
        ref={box}
        rows={1}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={onKeyDown}
        onPaste={onPaste}
        aria-label="Message"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={open ? `${listId}-${active}` : undefined}
      />
      {open && (
        <ul id={listId} className="cmd-list" role="listbox" aria-label="Skills and commands">
          {items.map((item, i) => (
            <li
              key={`${item.skill}-${item.name}`}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={i === active}
              className={`cmd-item${item.comesWith ? " later" : ""}`}
              title={item.comesWith ? `Comes with stage ${item.comesWith}` : undefined}
              onMouseEnter={() => setActive(i)}
              onMouseDown={(e) => {
                // The input keeps the focus.
                e.preventDefault();
                pick(item);
              }}
            >
              <span className="cmd-name">
                <code>/{item.name}</code>
                <span className="cmd-kind">{item.skill ? "skill" : "command"}</span>
                {item.comesWith && <span className="cmd-kind">from {item.comesWith}</span>}
              </span>
              <span className="cmd-desc">{item.description}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
