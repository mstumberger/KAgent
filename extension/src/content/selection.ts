// What is selected on the page, as text and as Markdown, and a link that opens the page at that text (docs/specs/extension.md 8.5).

import type { Draft } from "../shared/types.ts";
import { safeUrl, toMarkdown } from "./markdown.ts";

const MAX_SELECTION = 190_000;

/** The URL of the page without credentials and without its fragment; empty when it is not http or https. */
export function pageUrl(): string {
  const u = safeUrl(location.href, location.href);
  return u ? u.split("#")[0] ?? "" : "";
}

function fragmentWord(s: string): string {
  return encodeURIComponent(s).replace(/-/g, "%2D").replace(/,/g, "%2C");
}

/** A text-fragment directive (`#:~:text=`): the whole text when it is short, else its first and last words. */
export function textFragment(text: string): string {
  const words = text.replace(/\s+/g, " ").trim().split(" ").filter(Boolean);
  if (!words.length) return "";
  const full = words.join(" ");
  if (full.length <= 300) return `text=${fragmentWord(full)}`;
  const start = words.slice(0, 5).join(" ");
  const end = words.slice(-5).join(" ");
  return `text=${fragmentWord(start)},${fragmentWord(end)}`;
}

export function fragmentLink(text: string): string {
  const base = pageUrl();
  const frag = textFragment(text);
  return base && frag ? `${base}#:~:${frag}` : "";
}

function fieldSelection(): string {
  const a = document.activeElement;
  if (a instanceof HTMLTextAreaElement || (a instanceof HTMLInputElement && /^(text|search|url|email|tel)$/i.test(a.type))) {
    return a.value.slice(a.selectionStart ?? 0, a.selectionEnd ?? 0);
  }
  return "";
}

export interface Picked {
  text: string;
  markdown: string;
}

export function readSelection(menuText: string): Picked {
  const sel = window.getSelection();
  let text = "";
  const parts: string[] = [];
  if (sel && sel.rangeCount > 0 && !sel.isCollapsed) {
    text = sel.toString();
    for (let i = 0; i < sel.rangeCount; i++) {
      const range = sel.getRangeAt(i);
      parts.push(toMarkdown(range.cloneContents(), { base: location.href }));
    }
  }
  if (!text.trim()) text = fieldSelection() || menuText;
  const markdown = parts.join("\n\n").trim() || text.trim();
  return { text: text.trim().slice(0, MAX_SELECTION), markdown: markdown.slice(0, MAX_SELECTION) };
}

/** The image the owner clicked, read by the page's own rights: only possible when the browser lets this script read its pixels. */
export async function imageData(src: string): Promise<string> {
  const img = Array.from(document.images).find((i) => i.currentSrc === src || i.src === src);
  if (!img || !img.complete || !img.naturalWidth) return "";
  try {
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    canvas.getContext("2d")?.drawImage(img, 0, 0);
    const url = canvas.toDataURL("image/png");
    return url.startsWith("data:image/png;base64,") ? url.slice("data:image/png;base64,".length) : "";
  } catch {
    return "";
  }
}

export async function collect(ctx: { selectionText: string; linkUrl: string; srcUrl: string; wantImage: boolean }): Promise<Draft> {
  const { text, markdown } = readSelection(ctx.selectionText);
  const kind: Draft["kind"] = text ? "selection" : ctx.linkUrl ? "link" : ctx.srcUrl ? "image" : "page";
  return {
    kind,
    title: document.title.trim().slice(0, 200) || location.hostname,
    url: pageUrl(),
    selection: text,
    markdown,
    fragmentUrl: text ? fragmentLink(text) : "",
    linkUrl: safeUrl(ctx.linkUrl, location.href),
    imageUrl: safeUrl(ctx.srcUrl, location.href),
    imageData: ctx.wantImage && ctx.srcUrl ? await imageData(ctx.srcUrl) : "",
    blocks: [],
  };
}
