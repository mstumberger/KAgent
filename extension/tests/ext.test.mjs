#!/usr/bin/env node
// The wrapper of docs/specs/extension.md section 12.4 against fake `browser` and `chrome` objects: which namespace is used, and the id the
// daemon sees (the origin's host: the Chrome id, or Firefox's UUID and never the add-on ID). No browser, no network.
//   node extension/tests/ext.test.mjs   (the wrapper is bundled into a temp folder with the Vite of web/node_modules, as build.mjs does)

import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(join(resolve(here, "..", "..", "web"), "package.json"));
const { build } = await import(pathToFileURL(require.resolve("vite")).href);
const temp = mkdtempSync(join(tmpdir(), "kagent-ext-wrapper-"));
await build({
  configFile: false,
  root: join(here, ".."),
  logLevel: "warn",
  build: { outDir: temp, emptyOutDir: true, minify: false, target: "es2023", lib: { entry: join(here, "..", "src/shared/ext.ts"), formats: ["es"], fileName: () => "ext.js" } },
});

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

// The module picks from the global object when it loads: a Chrome-like global first.
globalThis.chrome = fakeChrome;
const { ext, pick, selfId } = await import(pathToFileURL(join(temp, "ext.js")).href);
rmSync(temp, { recursive: true, force: true });

check("chrome: the chrome namespace when there is no browser", ext === fakeChrome);
check("chrome: the id is the extension id", selfId() === CHROME_ID, selfId());
check("firefox: browser wins over chrome", pick({ browser: fakeFirefox, chrome: fakeChrome }) === fakeFirefox);
check("firefox: browser alone", pick({ browser: fakeFirefox }) === fakeFirefox);
check("firefox: the id is the origin's UUID, not the add-on ID", selfId(fakeFirefox) === UUID, selfId(fakeFirefox));
check("a browser without runtime is not taken", pick({ browser: {}, chrome: fakeChrome }) === fakeChrome);
check("a browser that is not an object is not taken", pick({ browser: "x", chrome: fakeChrome }) === fakeChrome);
let threw = false;
try {
  pick({});
} catch {
  threw = true;
}
check("no API at all is an error, not a silent undefined", threw);

console.log(`ext tests: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
