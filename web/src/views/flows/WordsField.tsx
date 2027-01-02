// A list of texts (the words of a command, the buttons of a question): one field each, so a word with spaces stays one.
interface Props {
  name: string;
  values: string[];
  /** The most entries. */
  max?: number;
  onChange: (values: string[]) => void;
}

export default function WordsField({ name, values, max, onChange }: Props) {
  return (
    <span className="fl-words">
      {values.map((v, i) => (
        <span className="fl-row" key={i}>
          <input aria-label={`${name} ${i + 1}`} value={v} onChange={(e) => onChange(values.map((x, j) => (j === i ? e.target.value : x)))} />
          <button type="button" aria-label={`Remove ${name} ${i + 1}`} onClick={() => onChange(values.filter((_, j) => j !== i))}>
            Remove
          </button>
        </span>
      ))}
      <button type="button" data-add-word={name} disabled={max !== undefined && values.length >= max} onClick={() => onChange([...values, ""])}>
        Add
      </button>
    </span>
  );
}
