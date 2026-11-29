// A tiny element builder for our own pages. Everything that came from a page or from the daemon is put in with `textContent`, never as HTML.

type Props = { [k: string]: string | boolean | ((e: Event) => void) | undefined };

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props = {}, ...kids: (Node | string)[]): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === false) continue;
    if (typeof v === "function") node.addEventListener(k.replace(/^on/, ""), v);
    else if (k === "class") node.className = String(v);
    else if (k === "text") node.textContent = String(v);
    else node.setAttribute(k, v === true ? "" : v);
  }
  for (const kid of kids) node.append(kid);
  return node;
}

export function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function kb(n: number): string {
  return `${Math.max(0, Math.round(n / 102.4) / 10)} KB`;
}
