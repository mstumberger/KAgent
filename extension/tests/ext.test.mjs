#!/usr/bin/env node
// The wrapper of docs/specs/extension.md section 12.4, bundled the way build.mjs bundles it (Vite of web/node_modules, `__BROWSER__` defined),
// against fake `browser` and `chrome` objects: the build decides the namespace, a page-supplied `browser` (a named element on `window` in a Chrome
// content script) never wins in the Chrome build, and the id the daemon sees is the origin's host (the Chrome id, or Firefox's UUID and never the
// add-on ID). No browser, no network.   node extension/tests/ext.test.mjs

import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(join(resolve(here, "..", "..", "web"), "package.json"));
const { build } = await import(pathToFileURL(require.resolve("vite")).href);

let failed = 0;
let passed = 0;
function check(name, ok, detail = "") {
  if (ok) passed += 1;
  else {
    failed += 1;
    console.error(`FAIL ${name} ${detail}`);
  }
}

const CHROME_ID = "fgpnachakbdlgiicefchelmchkodhplg";
const UUID = "2c127fa4-62c7-7e4f-90e5-472b45eecfdc";
const fakeChrome = { runtime: { id: CHROME_ID, getURL: (p) => `chrome-extension://${CHROME_ID}/${p}` } };
const fakeFirefox = { runtime: { id: "send-to-kagent@kagent.local", getURL: (p) => `moz-extension://${UUID}/${p}` } };
// What `<form id="browser"><input name="runtime"></form>` puts on `window` in a Chrome content script: an element with a `runtime`.
const pageForm = { tagName: "FORM", id: "browser", runtime: { tagName: "INPUT", name: "runtime" } };

const temp = mkdtempSync(join(tmpdir(), "kagent-ext-wrapper-"));
try {
  /** The wrapper as the build of browser `b` has it, loaded fresh with the given globals. */
  async function load(b, globals) {
    const out = join(temp, b);
    await build({
      configFile: false,
      root: join(here, ".."),
      logLevel: "warn",
      define: { __BROWSER__: JSON.stringify(b) },
      build: { outDir: out, emptyOutDir: true, minify: false, target: "es2023", lib: { entry: join(here, "..", "src/shared/ext.ts"), formats: ["es"], fileName: () => "ext.js" } },
    });
    delete globalThis.browser;
    delete globalThis.chrome;
    Object.assign(globalThis, globals);
    try {
      return await import(`${pathToFileURL(join(out, "ext.js")).href}?${b}`);
    } finally {
      delete globalThis.browser;
      delete globalThis.chrome;
    }
  }

  const c = await load("chrome", { chrome: fakeChrome, browser: pageForm });
  check("chrome build: chrome, even with a page-supplied browser that has a runtime", c.ext === fakeChrome);
  check("chrome build: the id is the extension id", c.selfId() === CHROME_ID, c.selfId());
  const f = await load("firefox", { browser: fakeFirefox, chrome: fakeChrome });
  check("firefox build: browser", f.ext === fakeFirefox);
  check("firefox build: the id is the origin's UUID, not the add-on ID", f.selfId() === UUID, f.selfId());
  check("selfId of a given API", c.selfId(fakeFirefox) === UUID && f.selfId(fakeChrome) === CHROME_ID);
} finally {
  rmSync(temp, { recursive: true, force: true });
}

console.log(`ext tests: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
