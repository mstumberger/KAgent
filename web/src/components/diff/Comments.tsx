// The comment of a line: the button on the line, and the box under it (diff.md section 9).
import { useState } from "react";
import { MAX_COMMENT, keyOf, type Notes, type Side } from "./review";

export function CommentButton({ notes, path, line, side }: { notes: Notes; path: string; line: number; side: Side }) {
  const key = keyOf(path, line, side);
  return (
    <button type="button" className="dv-add-comment" aria-label={`Comment on ${path} line ${line}`} title="Comment on this line" onClick={() => notes.open(key)}>
      Comment
    </button>
  );
}

function Editor({ notes, path, line, side, first }: { notes: Notes; path: string; line: number; side: Side; first: string }) {
  const [text, setText] = useState(first);
  const ok = text.trim().length > 0 && text.length <= MAX_COMMENT;
  const save = () => {
    if (ok) notes.save({ path, line, side, text: text.trim() });
  };
  return (
    <div className="dv-comment editing">
      <textarea
        autoFocus
        rows={2}
        maxLength={MAX_COMMENT}
        aria-label={`Comment on ${path} line ${line}`}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            save();
          } else if (e.key === "Escape") {
            e.preventDefault();
            notes.cancel();
          }
        }}
      />
      <div className="dv-comment-buttons">
        <button type="button" className="primary" disabled={!ok} onClick={save}>Save</button>
        <button type="button" onClick={notes.cancel}>Cancel</button>
        <span className="dv-comment-count">{text.length}/{MAX_COMMENT}</span>
      </div>
    </div>
  );
}

/** Under a row: the editor when this line is being edited, else its saved comment. Nothing when it has neither. */
export function LineComments({ notes, path, line, side }: { notes: Notes; path: string; line: number; side: Side }) {
  const key = keyOf(path, line, side);
  const saved = notes.comments[key];
  if (notes.editing === key) return <Editor notes={notes} path={path} line={line} side={side} first={saved?.text ?? ""} />;
  if (!saved) return null;
  return (
    <div className="dv-comment" data-line={line} data-side={side}>
      <span className="dv-comment-text">{saved.text}</span>
      <button type="button" aria-label={`Edit the comment on ${path} line ${line}`} onClick={() => notes.open(key)}>Edit</button>
      <button type="button" aria-label={`Remove the comment on ${path} line ${line}`} onClick={() => notes.remove(key)}>Remove</button>
    </div>
  );
}
