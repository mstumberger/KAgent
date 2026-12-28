// "Text from images (OCR)" of Settings -> Models -> Text from images (ocr.md section 10.4): two engines, each installed only when the owner clicks,
// the licence of OCRia-nano-1 shown first, a Try it button, and how the images of a conversation are sent (`vision.images`).
import { useCallback, useEffect, useRef, useState } from "react";
import { events } from "../../events";
import { Badge, Confirm, GroupCard, Row, type BadgeTone } from "../ui";
import Select from "../Select";
import { useSettingPatch } from "../useSettingPatch";
import { ENGINE_LABEL, ocrApi, type ImagesMode, type OcrEngineSetting, type OcrPage, type OcrPhase, type OcrView } from "./api";
import { InOldFolder } from "../local-models/InOldFolder";
import "./ocr.css";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const pct = (p: number | null) => `${Math.round((p ?? 0) * 100)}%`;
const mb = (n: number) => (n >= 1024 ? `${(n / 1024).toFixed(1)} GB` : `${n} MB`);

const STATE: Record<OcrPhase, { label: string; tone: BadgeTone }> = {
  notInstalled: { label: "Not installed", tone: "neutral" },
  downloading: { label: "Downloading", tone: "accent" },
  paused: { label: "Paused", tone: "warn" },
  installing: { label: "Installing", tone: "accent" },
  installed: { label: "Installed", tone: "ok" },
  failed: { label: "Failed", tone: "bad" },
};

function Progress({ value, label }: { value: number | null; label: string }) {
  return (
    <div className="ocr-progress" role="progressbar" aria-label={label} aria-valuenow={Math.round((value ?? 0) * 100)} aria-valuemin={0} aria-valuemax={100}>
      <span style={{ width: pct(value) }} />
    </div>
  );
}

export default function OcrCard() {
  const { save, report } = useSettingPatch();
  const [view, setView] = useState<OcrView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [read, setRead] = useState(false);
  const [removing, setRemoving] = useState<"ocria" | "tessdata" | null>(null);
  const [trying, setTrying] = useState(false);
  const [page, setPage] = useState<OcrPage | null>(null);
  const [tryError, setTryError] = useState<string | null>(null);
  const [full, setFull] = useState<{ text: string; source: string } | null>(null);
  const [fullError, setFullError] = useState<string | null>(null);
  const [fetching, setFetching] = useState(false);
  const file = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    try {
      setView(await ocrApi.view());
      setError(null);
    } catch (e) {
      setError(reason(e));
    }
  }, []);

  useEffect(() => {
    void load();
    return events.on((ev) => {
      if (ev.type === "ocrChanged" || ev.type === "modelDownloadsChanged") void load();
    });
  }, [load]);

  const act = async (what: string, run: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await run();
      if (done) report(done);
    } catch (e) {
      report(`${what} failed: ${reason(e)}`, true);
    } finally {
      setBusy(false);
      await load();
    }
  };

  if (!view) {
    return (
      <GroupCard title="Text from images (OCR)">
        {error ? (
          <div className="row ui-load-error">
            <p className="hint" role="alert">
              The state of the OCR engines could not be read: {error}
            </p>
            <button type="button" onClick={() => void load()}>
              Try again
            </button>
          </div>
        ) : (
          <p className="hint" role="status">
            Loading...
          </p>
        )}
      </GroupCard>
    );
  }
  const { ocria, tesseract } = view;
  const st = STATE[ocria.state];
  const working = ocria.state === "downloading" || ocria.state === "installing";
  const tess = tesseract.tessdata;

  const tryIt = async (f: File | undefined) => {
    if (!f) return;
    setTrying(true);
    setTryError(null);
    setPage(null);
    try {
      setPage(await ocrApi.read(f));
    } catch (e) {
      setTryError(reason(e));
    } finally {
      setTrying(false);
      if (file.current) file.current.value = "";
    }
  };

  // The full licence is fetched on this click and never by itself: the page shows it as plain text, never as HTML or Markdown.
  const showLicence = async () => {
    setFetching(true);
    setFullError(null);
    try {
      setFull(await ocrApi.licence());
    } catch (e) {
      setFullError(reason(e));
    } finally {
      setFetching(false);
    }
  };

  return (
    <GroupCard title="Text from images (OCR)" description="KAgent reads the text of an image on this machine, on the processor: nothing is uploaded. Nothing is downloaded until you press Install or Download.">
      <div className="ocr-card" data-state={ocria.state}>
        <Row label="OCRia-nano-1" hint="The default engine. Runs on the processor, about a quarter of a second for a screenshot. From LlamaIndex, under its own licence.">
          <div className="ocr-control">
            <Badge tone={st.tone}>
              {st.label}
              {ocria.state === "installed" && ocria.sizeMb ? `, ${mb(ocria.sizeMb)}` : ""}
            </Badge>
            {ocria.state === "installed" && (
              <button type="button" disabled={busy} onClick={() => setRemoving("ocria")}>
                Remove
              </button>
            )}
          </div>
        </Row>
        {ocria.state === "downloading" && <Progress value={ocria.progress} label="Downloading OCRia-nano-1" />}
        {ocria.state === "installing" && <p className="hint ocr-step">{ocria.step}...</p>}
        {ocria.error && (ocria.state === "failed" || ocria.state === "paused") && (
          <p className="lm-error ocr-error" role="alert">
            {ocria.error}
          </p>
        )}
        {ocria.state !== "installed" && !working && ocria.inOldFolder && <InOldFolder what="OCRia-nano-1" from={ocria.inOldFolder} />}
        {ocria.state !== "installed" && !working && !ocria.inOldFolder && (
          <div className="ocr-licence">
            <p>{ocria.licenceSummary}</p>
            <p>
              <a href={ocria.licenceUrl} target="_blank" rel="noreferrer">
                The model page and its licence
              </a>
            </p>
            <button type="button" disabled={fetching} onClick={() => void showLicence()}>
              {fetching ? "Fetching the licence..." : "Show the full licence"}
            </button>
            {fullError && (
              <p className="lm-error ocr-error" role="alert">
                {fullError}
              </p>
            )}
            {full && (
              <pre className="ocr-licence-full" aria-label="The full licence" data-source={full.source}>
                {full.text}
              </pre>
            )}
            <label className="ocr-accept">
              <input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} />
              <span>I have read the licence</span>
            </label>
            <button type="button" className="primary" disabled={busy || !read} title={read ? undefined : "Read the licence and tick the box first"} onClick={() => void act("Install", () => ocrApi.install("ocria", true), "Installing OCRia-nano-1")}>
              {ocria.state === "paused" ? "Resume" : ocria.state === "failed" ? "Try again" : "Install"}
            </button>
          </div>
        )}
        {ocria.state === "installed" && ocria.licence && (
          <details className="ocr-licence-text">
            <summary>The licence of the model (read from its LICENSE file)</summary>
            <pre>{ocria.licence}</pre>
          </details>
        )}

        <Row label="Tesseract (for Slovenian)" hint="Used when the text looks Slovenian: it reads č, š and ž better. KAgent never installs the program itself.">
          <div className="ocr-control">
            <Badge tone={tesseract.installed ? "ok" : "neutral"}>{tesseract.installed ? `Installed on this system: yes${tesseract.version ? ` (${tesseract.version})` : ""}` : "Installed on this system: no"}</Badge>
          </div>
        </Row>
        {!tesseract.installed && <p className="hint ocr-step">Install it with your package manager (the package is usually called tesseract-ocr). KAgent does not install it.</p>}
        {tesseract.installed && (
          <Row label="Slovenian language data" hint={tesseract.slvInSystem && !tess.installed ? "Found in the system: nothing to download." : `English and Slovenian, ${mb(tess.sizeMb)}, from the Tesseract project (Apache-2.0).`}>
            <div className="ocr-control">
              {tess.installed ? (
                <>
                  <Badge tone="ok">Downloaded</Badge>
                  <button type="button" disabled={busy} onClick={() => setRemoving("tessdata")}>
                    Remove
                  </button>
                </>
              ) : tesseract.slvInSystem ? (
                <Badge tone="ok">Found in the system</Badge>
              ) : tess.state === "downloading" ? (
                <Badge tone="accent">Downloading {pct(tess.progress)}</Badge>
              ) : tess.inOldFolder ? (
                <InOldFolder what="The language data" from={tess.inOldFolder} />
              ) : (
                <button type="button" disabled={busy} onClick={() => void act("Download", () => ocrApi.install("tessdata"), "Downloading the language data")}>
                  {tess.state === "failed" || tess.state === "paused" ? "Try again" : "Download"}
                </button>
              )}
            </div>
          </Row>
        )}
        {tess.state === "downloading" && !tess.installed && <Progress value={tess.progress} label="Downloading the language data" />}
        {tess.error && (
          <p className="lm-error ocr-error" role="alert">
            {tess.error}
          </p>
        )}

        <Row label="Engine" hint="Auto reads with OCRia and again with Tesseract when the text looks Slovenian and Tesseract has Slovenian data.">
          <Select aria-label="Engine" value={view.engine} onChange={(e) => void act("Saving", async () => void (await save("ocr", { engine: e.target.value as OcrEngineSetting })))}>
            <option value="auto">Auto</option>
            <option value="ocria">OCRia-nano-1 only</option>
            <option value="tesseract">Tesseract only</option>
          </Select>
        </Row>
        <Row
          label="Images in a conversation"
          hint={view.canRead ? "Text first sends what the picture says as text before the picture, so a model that cannot see still works. Text only never uploads a picture." : "Install an engine above first: with none, pictures go as pictures."}
        >
          <Select aria-label="Images in a conversation" value={view.images} disabled={!view.canRead && view.images === "picture"} onChange={(e) => void act("Saving", async () => void (await save("vision", { images: e.target.value as ImagesMode })))}>
            <option value="picture">Picture (as before)</option>
            <option value="textFirst">Text first, then the picture</option>
            <option value="textOnly">Text only, never upload a picture</option>
          </Select>
        </Row>
        {view.canRead && view.images === "picture" && <p className="hint ocr-step ocr-offer">An engine is installed, and pictures still go as pictures. Choose Text first to send the text read here ahead of the picture: it is exact, free and stays on this machine.</p>}

        <Row label="Try it" hint="Choose an image: PNG, JPEG or WebP, up to 20 MB. It is read here and not kept.">
          <div className="ocr-control">
            <input ref={file} type="file" accept="image/png,image/jpeg,image/webp" aria-label="Image to read" hidden onChange={(e) => void tryIt(e.target.files?.[0])} />
            <button type="button" disabled={!view.canRead || trying} title={view.canRead ? undefined : "Install an engine first"} onClick={() => file.current?.click()}>
              {trying ? "Reading..." : "Try it"}
            </button>
          </div>
        </Row>
        {tryError && (
          <p className="lm-error ocr-error" role="alert">
            {tryError}
          </p>
        )}
        {page && (
          <div className="ocr-result" aria-label="What was read">
            <p className="hint">
              Read by {ENGINE_LABEL[page.engine] ?? page.engine} in {page.ms} ms{page.note ? ` (${page.note})` : ""}
              {page.lowConfidence ? ": parts of this were hard to read" : ""}
            </p>
            <pre>{page.text || "(no text was found in the image)"}</pre>
          </div>
        )}
      </div>
      {removing && (
        <Confirm
          title={removing === "ocria" ? "Remove OCRia-nano-1?" : "Remove the language data?"}
          body={removing === "ocria" ? "The helper program and the model are deleted from this machine. You can install them again later." : "The English and Slovenian data KAgent downloaded is deleted. You can download it again later."}
          confirmLabel="Remove"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const what = removing;
            setRemoving(null);
            void act("Remove", () => ocrApi.remove(what), "Removed");
          }}
        />
      )}
    </GroupCard>
  );
}
