// HTML to Markdown for a selection or a block (docs/specs/extension.md section 8.5), by hand, no library. The page is hostile, so:
// the DOM is only WALKED: a whitelist of elements is read, everything else is read as its text or dropped; the only attributes ever read
// are `href`, `src`, `alt` and the language class of a code block, and an address is kept only when it is http or https. A `<script>`,
// a `<style>`, an `onerror=` or a `javascript:` link comes out as nothing or as plain text, never as something that runs.

const SKIP = new Set([
  "script", "style", "iframe", "object", "embed", "svg", "noscript", "template", "form", "input", "button", "select", "textarea", "option",
  "head", "title", "meta", "link", "canvas", "video", "audio", "math", "dialog", "frame", "frameset", "applet", "base", "datalist", "map",
]);
const BLOCKS = new Set([
  "div", "section", "article", "main", "header", "footer", "aside", "nav", "figure", "figcaption", "details", "summary", "address", "dl", "dt", "dd",
  "fieldset", "legend", "body", "html", "hgroup", "center",
]);
const MAX_DEPTH = 60;
const MAX_OUT = 400_000;

export interface Options {
  /** The address relative links are resolved against. */
  base: string;
}

function escapeText(text: string): string {
  return text.replace(/[\\`*_[\]<>]/g, "\\$&").replace(/^(\s*)([#>+-]|\d+\.)(\s)/gm, "$1\\$2$3");
}

/** An http or https address, or empty. */
export function safeUrl(raw: string | null, base: string): string {
  if (!raw) return "";
  try {
    const u = new URL(raw.trim(), base);
    if (u.protocol !== "http:" && u.protocol !== "https:") return "";
    u.username = "";
    u.password = "";
    return u.href;
  } catch {
    return "";
  }
}

function isElement(n: Node): n is Element {
  return n.nodeType === 1;
}

function tagOf(el: Element): string {
  return el.localName.toLowerCase();
}

/** Line breaks cleaned: spaces around them go, but two or more before one stay (a hard break). */
function tidy(text: string): string {
  return text.replace(/ +\n/g, (m) => (m.length >= 3 ? "  \n" : "\n")).replace(/\n +/g, "\n");
}

function collapse(text: string): string {
  return text.replace(/[ \t\r\n\f\u00a0]+/g, " ");
}

class Converter {
  out = 0;
  private readonly opts: Options;
  constructor(opts: Options) {
    this.opts = opts;
  }

  /** The inline content of `node`'s children, on one line. */
  inline(node: Node, depth: number): string {
    let s = "";
    for (const child of Array.from(node.childNodes)) s += this.inlineNode(child, depth + 1);
    return s;
  }

  private inlineNode(n: Node, depth: number): string {
    if (depth > MAX_DEPTH) return "";
    if (n.nodeType === 3) return escapeText(collapse(n.nodeValue ?? ""));
    if (!isElement(n)) return "";
    const tag = tagOf(n);
    if (SKIP.has(tag) || n.hasAttribute("hidden")) return "";
    const inner = (): string => this.inline(n, depth);
    switch (tag) {
      case "br":
        return "  \n";
      case "strong":
      case "b": {
        const t = inner().trim();
        return t ? `**${t}**` : "";
      }
      case "em":
      case "i": {
        const t = inner().trim();
        return t ? `*${t}*` : "";
      }
      case "code":
      case "kbd":
      case "samp": {
        const t = (n.textContent ?? "").replace(/\s+/g, " ").trim();
        if (!t) return "";
        const fence = t.includes("`") ? "``" : "`";
        return `${fence}${t}${fence}`;
      }
      case "a": {
        const href = safeUrl(n.getAttribute("href"), this.opts.base);
        const t = inner().trim();
        if (!href) return t;
        return `[${t || href}](${href.replace(/[()]/g, encodeURIComponent)})`;
      }
      case "img": {
        const alt = collapse(n.getAttribute("alt") ?? "").trim();
        const src = safeUrl(n.getAttribute("src"), this.opts.base);
        if (!src) return escapeText(alt);
        return `![${alt.replace(/[[\]]/g, "")}](${src.replace(/[()]/g, encodeURIComponent)})`;
      }
      default:
        if (BLOCKS.has(tag) || /^(p|h[1-6]|ul|ol|li|pre|blockquote|table|tr|td|th|hr)$/.test(tag)) return ` ${this.inline(n, depth)} `;
        return inner();
    }
  }

  /** Block-level Markdown of `node`'s children. */
  blocks(node: Node, depth: number): string[] {
    const parts: string[] = [];
    let run = "";
    const flush = (): void => {
      const t = tidy(run).replace(/ {2,}(?!\n)/g, " ").trim();
      if (t) parts.push(t);
      run = "";
    };
    for (const child of Array.from(node.childNodes)) {
      if (this.out > MAX_OUT || depth > MAX_DEPTH) break;
      if (child.nodeType === 3) {
        run += escapeText(collapse(child.nodeValue ?? ""));
        continue;
      }
      if (!isElement(child)) continue;
      const tag = tagOf(child);
      if (SKIP.has(tag) || child.hasAttribute("hidden")) continue;
      const block = this.block(child, tag, depth + 1);
      if (block === null) {
        run += this.inlineNode(child, depth + 1);
        continue;
      }
      flush();
      if (block) {
        this.out += block.length;
        parts.push(block);
      }
    }
    flush();
    return parts;
  }

  /** The Markdown of one block element, `null` when it is inline (the caller keeps it in the running line). */
  private block(el: Element, tag: string, depth: number): string | null {
    if (/^h[1-6]$/.test(tag)) {
      const t = this.inline(el, depth).replace(/\s+/g, " ").trim();
      return t ? `${"#".repeat(Number(tag[1]))} ${t}` : "";
    }
    switch (tag) {
      case "p":
        return tidy(this.inline(el, depth)).replace(/ {2,}(?!\n)/g, " ").trim();
      case "hr":
        return "---";
      case "pre":
        return this.pre(el);
      case "blockquote":
        return this.blocks(el, depth).join("\n\n").split("\n").map((l) => (l ? `> ${l}` : ">")).join("\n");
      case "ul":
      case "ol":
        return this.list(el, tag === "ol", 0, depth);
      case "table":
        return this.table(el, depth);
      case "li":
        return this.blocks(el, depth).join("\n\n");
      default:
        return BLOCKS.has(tag) ? this.blocks(el, depth).join("\n\n") : null;
    }
  }

  private pre(el: Element): string {
    const code = el.querySelector("code");
    const text = (code ?? el).textContent ?? "";
    const lang = /(?:^|\s)(?:language|lang)-([a-z0-9+#-]{1,20})(?:\s|$)/i.exec(code?.getAttribute("class") ?? el.getAttribute("class") ?? "")?.[1] ?? "";
    const body = text.replace(/\r\n?/g, "\n").replace(/\n+$/, "");
    let fence = "```";
    while (body.includes(fence)) fence += "`";
    return `${fence}${lang}\n${body}\n${fence}`;
  }

  private list(el: Element, ordered: boolean, level: number, depth: number): string {
    const lines: string[] = [];
    let n = Number.parseInt(el.getAttribute("start") ?? "1", 10);
    if (!Number.isFinite(n)) n = 1;
    for (const li of Array.from(el.children)) {
      if (tagOf(li) !== "li") continue;
      const mark = ordered ? `${n++}. ` : "- ";
      const pad = " ".repeat(mark.length);
      const own: Node[] = [];
      const nested: Element[] = [];
      for (const c of Array.from(li.childNodes)) {
        if (isElement(c) && (tagOf(c) === "ul" || tagOf(c) === "ol")) nested.push(c);
        else own.push(c);
      }
      const holder = li.ownerDocument.createDocumentFragment();
      for (const c of own) holder.appendChild(c.cloneNode(true));
      const text = this.blocks(holder, depth + 1).join("\n\n").replace(/\n(?=[^\n])/g, `\n${pad}`);
      lines.push(`${mark}${text}`.replace(/\s+$/, ""));
      for (const sub of nested) lines.push(this.list(sub, tagOf(sub) === "ol", level + 1, depth + 1).split("\n").map((l) => `${pad}${l}`).join("\n"));
    }
    return lines.join("\n");
  }

  private table(el: Element, depth: number): string {
    const rows: string[][] = [];
    for (const tr of Array.from(el.querySelectorAll("tr"))) {
      if (tr.closest("table") !== el) continue;
      const cells = Array.from(tr.children).filter((c) => tagOf(c) === "td" || tagOf(c) === "th");
      rows.push(cells.map((c) => this.inline(c, depth + 1).replace(/\s+/g, " ").replace(/\|/g, "\\|").trim()));
    }
    const width = Math.max(0, ...rows.map((r) => r.length));
    if (!rows.length || !width) return "";
    const fill = (r: string[]): string => `| ${Array.from({ length: width }, (_, i) => r[i] ?? "").join(" | ")} |`;
    const [head, ...rest] = rows as [string[], ...string[][]];
    return [fill(head), `| ${Array.from({ length: width }, () => "---").join(" | ")} |`, ...rest.map(fill)].join("\n");
  }
}

/** The Markdown of a node (an element, or the fragment a selection was cloned into). */
export function toMarkdown(root: Node, opts: Options): string {
  const c = new Converter(opts);
  const start = isElement(root) && !SKIP.has(tagOf(root)) && !BLOCKS.has(tagOf(root)) ? wrapped(root) : root;
  return c.blocks(start, 0).join("\n\n").replace(/\n{3,}/g, "\n\n").trim();
}

/** An element that is itself the block (a `p`, a `table`, a `pre`): convert it as the child of a holder. */
function wrapped(el: Element): Node {
  const holder = el.ownerDocument.createDocumentFragment();
  holder.appendChild(el.cloneNode(true));
  return holder;
}
