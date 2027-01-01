// A report in the side pane (research.md sections 1, 3 and 5): sentences with the numbers of their claims; a number opens the quote as it
// stands on the page. Everything is text: no Markdown, no HTML, no pictures. The only links are the addresses KAgent read.
import { Fragment, useEffect, useState } from "react";
import type { SideTab } from "../work/state";
import { readReport, type FullJob, type Point, type Report } from "./research";
import "./research.css";

export default function ResearchPane({ tab }: { tab: SideTab }) {
  const [job, setJob] = useState<FullJob | null>(null);
  const [error, setError] = useState("");
  const id = tab.taskId ?? "";
  useEffect(() => {
    let here = true;
    readReport(tab.sessionId, id).then(
      (j) => here && setJob(j),
      (e: unknown) => here && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      here = false;
    };
  }, [tab.sessionId, id]);
  const r = job?.report;
  return (
    <div className="pane-research">
      <div className="pane-scroll">
        {error && <div className="research-error">{error}</div>}
        {job && !r && <div className="work-empty">There is no report</div>}
        {r && <Body r={r} />}
      </div>
      {r && job.markdown && (
        <div className="research-foot">
          <span>KAgent checked that each quote stands on its page. It did not check that the page is right.</span>
          <button type="button" onClick={() => save(job.markdown ?? "", r.question)}>
            Save
          </button>
        </div>
      )}
    </div>
  );
}

/** The report as a Markdown file, through the browser's own download. */
function save(markdown: string, question: string) {
  const name = question.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "").slice(0, 60) || "research";
  const url = URL.createObjectURL(new Blob([markdown], { type: "text/markdown" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = `${name}.md`;
  a.click();
  URL.revokeObjectURL(url);
}

function Body({ r }: { r: Report }) {
  return (
    <article className="research-report">
      <h2>{r.question}</h2>
      {r.answer.map((p, i) => (
        <Sentence key={i} p={p} r={r} />
      ))}
      {r.findings.map((f, i) => (
        <section key={i}>
          <h3>{f.title}</h3>
          {f.points.map((p, k) => (
            <Sentence key={k} p={p} r={r} />
          ))}
        </section>
      ))}
      {r.disagree.length > 0 && (
        <section>
          <h3>Where the sources disagree</h3>
          {r.disagree.map((p, i) => (
            <Sentence key={i} p={p} r={r} />
          ))}
        </section>
      )}
      {r.open.length > 0 && (
        <section className="research-open">
          <h3>Not verified</h3>
          <ul>
            {r.open.map((o, i) => (
              <li key={i}>{o}</li>
            ))}
          </ul>
        </section>
      )}
      {r.sources.length > 0 && (
        <section className="research-sources">
          <h3>Sources</h3>
          <ul>
            {r.sources.map((s, i) => (
              <li key={i}>
                <SourceLink s={s} />
                {s.cut && <span className="research-dim"> (only its first part was read)</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
    </article>
  );
}

function SourceLink({ s }: { s: Report["sources"][number] }) {
  const web = /^https?:\/\//.test(s.url);
  const text = `${s.title || s.host} - ${s.host}`;
  return web ? (
    <a href={s.url} target="_blank" rel="noopener noreferrer" title={s.url}>
      {text}
    </a>
  ) : (
    <span>{text}</span>
  );
}

function Sentence({ p, r }: { p: Point; r: Report }) {
  const [open, setOpen] = useState<number | null>(null);
  const claim = open === null ? undefined : r.claims[open - 1];
  const source = claim && r.sources[claim.source];
  return (
    <div className="research-point">
      <p>
        {p.text}
        {p.claims.map((n) => (
          <Fragment key={n}>
            {" "}
            <button type="button" className="research-ref" aria-expanded={open === n} aria-label={`Quote ${n}`} onClick={() => setOpen(open === n ? null : n)}>
              [{n}]
            </button>
          </Fragment>
        ))}
        {p.notInSource.length > 0 && <span className="research-mark"> (not in the source: {p.notInSource.join(", ")})</span>}
      </p>
      {claim && source && (
        <blockquote className="research-quote">
          <q>{claim.quote}</q>
          <footer>
            <SourceLink s={source} />
            <span className="research-dim"> read {new Date(source.readAt).toLocaleString()}</span>
          </footer>
        </blockquote>
      )}
    </div>
  );
}
