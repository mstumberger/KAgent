// A render counter for the speed tests (ui-performance.md section 2). It exists only in a build made with
// `vite build --mode perf` (`__RENDER_COUNT__`): in every other build the branch is false and this is an empty function.
declare const __RENDER_COUNT__: boolean;

/** Count one render of the component `name`: `window.__renders[name]`. */
export function countRender(name: string): void {
  if (!__RENDER_COUNT__) return;
  const w = window as unknown as { __renders?: Record<string, number> };
  const counts = (w.__renders ??= {});
  counts[name] = (counts[name] ?? 0) + 1;
}
