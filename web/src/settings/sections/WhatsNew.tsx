// What's new (whats-new.md section 7.3): the versions of the list, the features with their steps and pictures, and the lines that have no
// entry of their own. The list is data: a string that is not plain is shown as text, a picture only from the shipped set.
import { useEffect, useState } from "react";
import Markdown from "../../components/Markdown";
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import { isPlain, pictureUrl, readWhatsNew, type WhatsNew, type WhatsNewFeature, type WhatsNewVersion } from "../../whatsNew";
import "../../whats-new.css";

const NOT_TRIED = "not tried for real yet";

/** A sentence of the list: through the markdown renderer when it is plain, else as the text it is. */
function Words({ text, className }: { text: unknown; className?: string }) {
  if (typeof text !== "string") return null;
  if (isPlain(text)) return <div className={className}><Markdown text={text} /></div>;
  return <p className={`${className ?? ""} wn-plain`.trim()} data-plain-text>{text}</p>;
}

const list = <T,>(x: T[] | undefined): T[] => (Array.isArray(x) ? x : []);

function byArea<T extends { area: string }>(items: T[] | undefined): [string, T[]][] {
  const out: [string, T[]][] = [];
  for (const item of list(items)) {
    const row = out.find(([a]) => a === item.area);
    if (row) row[1].push(item);
    else out.push([String(item.area), [item]]);
  }
  return out;
}

function Feature({ f, enlarge }: { f: WhatsNewFeature; enlarge: (url: string) => void }) {
  const pictures = (Array.isArray(f.pictures) ? f.pictures : []).map((p) => pictureUrl(p, f.id)).filter((u): u is string => u !== null);
  const steps = Array.isArray(f.steps) ? f.steps : [];
  return (
    <article className="wn-feature" data-feature={String(f.id)}>
      <h4>
        {String(f.title)}
        {f.notTried && <span className="ui-badge ui-warn">{NOT_TRIED}</span>}
      </h4>
      <Words text={f.text} className="wn-text" />
      {steps.length > 0 && (
        <ol className="wn-steps">
          {steps.map((s, i) => (
            <li key={i}>{isPlain(s) ? <Markdown text={s} /> : <span className="wn-plain" data-plain-text>{String(s)}</span>}</li>
          ))}
        </ol>
      )}
      {pictures.length > 0 && (
        <div className="wn-pictures">
          {pictures.map((url) => (
            <button key={url} type="button" onClick={() => enlarge(url)} aria-label={`Enlarge the picture of ${String(f.title)}`}>
              <img src={url} alt={`${String(f.title)}`} loading="lazy" />
            </button>
          ))}
        </div>
      )}
    </article>
  );
}

function Version({ v, installed, enlarge }: { v: WhatsNewVersion; installed: boolean; enlarge: (url: string) => void }) {
  const summaries = new Map(list(v.summaries).map((s) => [s.area, s.text]));
  const features = byArea(v.features);
  const lines = byArea(v.lines);
  return (
    <GroupCard>
      <div className="wn-version" data-version={String(v.version)}>
        <div className="wn-head">
          <h3>{String(v.version)}</h3>
          {installed && <span className="ui-badge ui-ok">Installed</span>}
        </div>
        {features.map(([area, items]) => (
          <section key={area}>
            <h5 className="wn-area">{area}</h5>
            {summaries.has(area) && <Words text={summaries.get(area)} className="wn-summary" />}
            {items.map((f) => (
              <Feature key={f.id} f={f} enlarge={enlarge} />
            ))}
          </section>
        ))}
        {lines.length > 0 && (
          <section data-also>
            <h5 className="wn-area">Also in this version</h5>
            {lines.map(([area, items]) => (
              <div key={area}>
                <p className="hint">{area}</p>
                <ul className="wn-lines">
                  {items.map((l, i) => (
                    <li key={i}>
                      <Words text={l.text} />
                      {l.notTried && <span className="wn-not-tried">{NOT_TRIED}</span>}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </section>
        )}
      </div>
    </GroupCard>
  );
}

export default function WhatsNewSection({ title, description }: SectionProps) {
  const [whatsNew, setList] = useState<WhatsNew | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [big, setBig] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    readWhatsNew().then(
      (l) => {
        if (alive) setList(l);
      },
      (e: unknown) => {
        if (alive) setFailed(String(e));
      },
    );
    return () => {
      alive = false;
    };
  }, []);
  return (
    <SectionPage title={title} description={description}>
      {failed && <p className="ui-inline-bad">The list could not be read: {failed}</p>}
      {!whatsNew && !failed && <p className="hint">Reading the list...</p>}
      {whatsNew && whatsNew.versions.length === 0 && <p className="hint">There is nothing to show for this build.</p>}
      {whatsNew?.versions.map((v) => (
        <Version key={v.version} v={v} installed={v.version === whatsNew.installed} enlarge={setBig} />
      ))}
      {big && (
        <div className="wn-enlarged" role="dialog" aria-label="Picture" onClick={() => setBig(null)}>
          <img src={big} alt="" />
        </div>
      )}
    </SectionPage>
  );
}
