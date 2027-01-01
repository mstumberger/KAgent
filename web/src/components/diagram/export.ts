// Save as SVG and Save as PNG (diagrams.md section 9.6), for every type. A copy of the drawing, without what is chosen or dimmed,
// gets the styles of a fixed list written into it, so the file stands alone. Everything is made in the page.

const NS = "http://www.w3.org/2000/svg";
const STYLES = [
  "fill", "fill-opacity", "stroke", "stroke-width", "stroke-opacity", "stroke-dasharray", "stroke-linecap", "stroke-linejoin",
  "opacity", "paint-order", "font-family", "font-size", "font-weight",
];
/** The attributes that stay: what draws. Classes, states, roles and handlers of the page do not go into a file. */
const KEPT = new Set([
  "x", "y", "width", "height", "rx", "ry", "d", "x1", "y1", "x2", "y2", "cx", "cy", "r", "points", "transform", "text-anchor", "viewBox",
]);
const PNG_MAX_SIDE = 8192;
/** Characters an XML file cannot hold. */
const NOT_XML = /[^\t\n\r\u{20}-\u{d7ff}\u{e000}-\u{fffd}\u{10000}-\u{10ffff}]/gu;

/** The file name of a title: letters, digits and hyphens, at most 60 characters. */
export function fileName(title: string): string {
  const words = title.replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-+/, "");
  return [...words].slice(0, 60).join("").replace(/-+$/, "") || "diagram";
}

/** The natural size of a drawing, whatever it is shown at. */
function sizeOf(svg: SVGSVGElement): { width: number; height: number } {
  const box = svg.viewBox.baseVal;
  if (box && box.width > 0) return { width: box.width, height: box.height };
  return { width: Number(svg.getAttribute("width")), height: Number(svg.getAttribute("height")) };
}

function bare(svg: SVGSVGElement): SVGSVGElement {
  const copy = svg.cloneNode(true) as SVGSVGElement;
  for (const el of [copy, ...copy.querySelectorAll("*")]) {
    for (const name of ["data-dim", "data-chosen"]) el.removeAttribute(name);
  }
  return copy;
}

/** Writes the computed styles of `copy` (which is in the document) into it, and drops every attribute that does not draw. */
function writeStyles(copy: SVGSVGElement) {
  const elements = [copy, ...copy.querySelectorAll<SVGElement>("*")];
  const styles = elements.map((el) => {
    const computed = getComputedStyle(el);
    return STYLES.map((p) => `${p}:${computed.getPropertyValue(p)}`).join(";");
  });
  elements.forEach((el, i) => {
    for (const attr of [...el.attributes]) if (!KEPT.has(attr.name)) el.removeAttribute(attr.name);
    if (el.localName !== "title" && el.localName !== "desc") el.setAttribute("style", styles[i]);
  });
  const walker = document.createTreeWalker(copy, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) node.nodeValue = (node.nodeValue ?? "").replace(NOT_XML, " ");
}

/** The whole drawing inside `root` as one SVG: a sequence and a waterfall are two, the fixed head above the rows. */
export function standaloneSvg(root: Element): { text: string; width: number; height: number } {
  const parts = [...root.querySelectorAll<SVGSVGElement>(".dg-scroll svg.dg-svg")];
  if (!parts.length) throw new Error("no drawing to save");
  const sizes = parts.map(sizeOf);
  const width = Math.ceil(Math.max(...sizes.map((s) => s.width)));
  const height = Math.ceil(sizes.reduce((sum, s) => sum + s.height, 0));
  const out = document.createElementNS(NS, "svg");
  out.setAttribute("xmlns", NS);
  out.setAttribute("width", String(width));
  out.setAttribute("height", String(height));
  out.setAttribute("viewBox", `0 0 ${width} ${height}`);
  const ground = document.createElementNS(NS, "rect");
  ground.setAttribute("width", String(width));
  ground.setAttribute("height", String(height));
  ground.setAttribute("style", `fill:${getComputedStyle(document.documentElement).getPropertyValue("--glass").trim()}`);
  out.appendChild(ground);

  const hidden = document.createElement("div");
  hidden.style.cssText = "position:absolute;left:-100000px;top:0;visibility:hidden";
  document.body.appendChild(hidden);
  try {
    let y = 0;
    parts.forEach((part, i) => {
      const copy = bare(part);
      hidden.appendChild(copy);
      writeStyles(copy);
      copy.setAttribute("y", String(y));
      copy.setAttribute("width", String(sizes[i].width));
      copy.setAttribute("height", String(sizes[i].height));
      out.appendChild(copy);
      y += sizes[i].height;
    });
  } finally {
    hidden.remove();
  }
  return { text: new XMLSerializer().serializeToString(out), width, height };
}

function download(blob: Blob, name: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  setTimeout(() => {
    URL.revokeObjectURL(link.href);
  }, 10_000);
}

export function saveSvg(root: Element, title: string) {
  download(new Blob([standaloneSvg(root).text], { type: "image/svg+xml" }), `${fileName(title)}.svg`);
}

/** Twice the size, less when a side would pass 8192 px. */
export async function savePng(root: Element, title: string): Promise<void> {
  const { text, width, height } = standaloneSvg(root);
  const scale = Math.min(2, PNG_MAX_SIDE / Math.max(width, height));
  const url = URL.createObjectURL(new Blob([text], { type: "image/svg+xml" }));
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(width * scale);
    canvas.height = Math.floor(height * scale);
    const context = canvas.getContext("2d");
    if (!context) throw new Error("no canvas");
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
    if (!blob) throw new Error("the picture is too large");
    download(blob, `${fileName(title)}.png`);
  } finally {
    URL.revokeObjectURL(url);
  }
}
