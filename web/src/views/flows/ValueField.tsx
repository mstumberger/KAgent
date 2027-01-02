// A `value` of a decision: text, a number, or true or false (flows.md section 2.2).
import Select from "../../settings/Select";

interface Props {
  name: string;
  value: unknown;
  max?: number;
  onChange: (value: string | number | boolean) => void;
}

export default function ValueField({ name, value, max, onChange }: Props) {
  const type = typeof value === "number" ? "number" : typeof value === "boolean" ? "boolean" : "text";
  const as = (next: string) => {
    const text = String(value ?? "");
    onChange(next === "number" ? Number(text) || 0 : next === "boolean" ? text === "true" : text);
  };
  return (
    <span className="fl-row">
      <Select aria-label={`${name} type`} value={type} onChange={(e) => as(e.target.value)}>
        <option value="text">text</option>
        <option value="number">number</option>
        <option value="boolean">true or false</option>
      </Select>
      {type === "boolean" ? (
        <Select aria-label={name} value={String(value)} onChange={(e) => onChange(e.target.value === "true")}>
          <option value="true">true</option>
          <option value="false">false</option>
        </Select>
      ) : type === "number" ? (
        <input type="number" aria-label={name} value={value as number} onChange={(e) => onChange(Number(e.target.value))} />
      ) : (
        <input aria-label={name} maxLength={max} value={typeof value === "string" ? value : ""} onChange={(e) => onChange(e.target.value)} />
      )}
    </span>
  );
}
