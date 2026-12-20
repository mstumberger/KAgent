// The settings of the sources (training.md sections 7 and 18): the size above which a file of the owner's code is left out, and whether a
// dataset without a known licence may be used.
import { Field, GroupCard, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import type { Overview } from "./api";

const kbOk = (n: number) => Number.isInteger(n) && n >= 4 && n <= 1024;

export default function SourceSettings({ view, onChange }: { view: Overview; onChange: () => void }) {
  const { save } = useSettingPatch();
  const [kb, setKb, dirty] = useDraft(String(view.settings.maxFileKb));
  return (
    <GroupCard title="Sources" description="What a run may read beyond the shipped taxonomy.">
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (dirty && kbOk(Number(kb))) void save("training", { maxFileKb: Number(kb) }).then(onChange);
        }}
      >
        <Field label="Largest file of your code" hint="In KB, 4 to 1024. A larger file is left out.">
          <input type="number" aria-label="Largest file of your code" min={4} max={1024} value={kb} onChange={(e) => setKb(e.target.value)} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!dirty || !kbOk(Number(kb))}>
            Save size
          </button>
        </div>
      </form>
      <Toggle label="Allow datasets without a known licence" checked={view.settings.allowUnknownLicence} onChange={(on) => void save("training", { allowUnknownLicence: on }).then(onChange)} />
    </GroupCard>
  );
}
