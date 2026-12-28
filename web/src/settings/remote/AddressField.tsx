// The address the Gateway listens on: free text, filled with the suggested address until the owner types or saves one, and the other
// addresses of this machine as buttons under it (remote.md section 6.5). Names and addresses are drawn as text only.
import type { Candidate, Mode } from "./api";
import FormField from "./FormField";

/** What a mode is filled with: the preferred address of its own kind. Mode public and off get none. */
export function suggested(candidates: Candidate[], mode: Mode): string {
  if (mode !== "lan" && mode !== "vpn") return "";
  return candidates.find((c) => c.kind === mode && c.preferred && c.modes.includes(mode))?.address ?? "";
}

interface Props {
  mode: Mode;
  candidates: Candidate[];
  value: string;
  onChange: (value: string) => void;
  error: string | null;
}

export default function AddressField({ mode, candidates, value, onChange, error }: Props) {
  const choices = candidates.filter((c) => c.modes.includes(mode));
  const nothingElse = choices.length === 1 && choices[0].address === value;
  return (
    <div className="remote-address">
      <FormField name="address" label="Address the Gateway listens on" hint="An IP address of this machine." value={value} onChange={onChange} error={error} />
      {choices.length > 0 && !nothingElse && (
        <div className="remote-choices" role="group" aria-label="Addresses of this machine">
          {choices.map((c) => (
            <button key={`${c.interface} ${c.address}`} type="button" aria-pressed={c.address === value} onClick={() => onChange(c.address)}>
              {c.address} ({c.interface})
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
