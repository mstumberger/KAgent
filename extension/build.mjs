#!/usr/bin/env node
// Builds the extension (docs/specs/extension.md sections 8.2 and 12.4) with what web/ already has: Vite (its JavaScript API) for the bundles
// and tsc for the type check. Nothing is installed and nothing is downloaded. One source tree, one build per browser: extension/dist/chrome
// and extension/dist/firefox, each with its own manifest made from extension/manifest.json.
//
//   node extension/build.mjs [--browser chrome|firefox] [--out <dir>] [--daemon <origin>] [--host <origin>] [--check] [--tests]
//
// --browser builds one browser only. --out builds one browser (--browser, default chrome) into that folder.
// --daemon and --host are for tests only: the stand-in daemon's address (one more host permission, and the address the worker calls) and the
// address of the fixture pages (one more host permission, so the content script can be injected without a click on a menu).
// --check runs `tsc --noEmit` and stops. --tests also writes tests/dist/markdown.js, the converter as a module for the headless suite.

import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const web = resolve(here, "..", "web");
const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const value = (name, fallback) => (args.includes(name) ? args[args.indexOf(name) + 1] : fallback);

const DEFAULT_DAEMON = "http://127.0.0.1:7878";
const daemon = value("--daemon", DEFAULT_DAEMON);
const BROWSERS = ["chrome", "firefox"];
const browser = value("--browser", "");
if (browser && !BROWSERS.includes(browser)) throw new Error("--browser is chrome or firefox");
const given = value("--out", "");
/** [browser, folder] of each build. */
const outputs = given ? [[browser || "chrome", resolve(given)]] : (browser ? [browser] : BROWSERS).map((b) => [b, join(here, "dist", b)]);

/** The id Firefox knows the add-on by (browser_specific_settings.gecko.id): needed to sign an MV3 add-on or load an unsigned .xpi. */
const GECKO_ID = "send-to-kagent@kagent.local";

/** The manifest of one browser, made from the source manifest (which is the Chrome one). Firefox (section 12.3): an event page in place of
 * the service worker, no `key` and no `minimum_chrome_version`, and its own settings. */
function manifestFor(b, base) {
  const m = structuredClone(base);
  if (b === "chrome") return m;
  delete m.key;
  delete m.minimum_chrome_version;
  m.background = { scripts: [base.background.service_worker], type: base.background.type };
  m.browser_specific_settings = { gecko: { id: GECKO_ID, strict_min_version: "140.0", data_collection_permissions: { required: ["websiteContent"] } } };
  return m;
}

function typecheck() {
  const tsc = join(web, "node_modules", ".bin", "tsc");
  const r = spawnSync(tsc, ["--noEmit", "-p", join(here, "tsconfig.json")], { stdio: "inherit" });
  if (r.status !== 0) process.exit(r.status ?? 1);
}

if (flag("--check")) {
  typecheck();
  process.exit(0);
}

const require = createRequire(join(web, "package.json"));
const { build } = await import(pathToFileURL(require.resolve("vite")).href);

/** One bundle of browser `b`: `entry` into `out/<file>`, as a module (the worker) or a classic script (everything else). `__BROWSER__` is `b`,
 * so the bundle holds only that browser's branch of src/shared/ext.ts. */
async function bundle(b, out, entry, file, format) {
  if (!existsSync(join(here, entry))) return;
  await build({
    configFile: false,
    root: here,
    logLevel: "warn",
    define: { __DAEMON__: JSON.stringify(daemon), __BROWSER__: JSON.stringify(b) },
    build: {
      outDir: out,
      emptyOutDir: false,
      minify: false,
      sourcemap: false,
      target: "es2023",
      lib: { entry: join(here, entry), formats: [format], name: "kagentExtension", fileName: () => file },
    },
  });
}

typecheck();
const base = JSON.parse(readFileSync(join(here, "manifest.json"), "utf8"));
for (const extra of [daemon !== DEFAULT_DAEMON ? daemon : "", value("--host", "")]) {
  if (!extra) continue;
  if (!/^http:\/\/127\.0\.0\.1:\d{2,5}$/.test(extra)) throw new Error("--daemon and --host are http://127.0.0.1:<port>");
  base.host_permissions = [...base.host_permissions, `${extra}/*`];
}
for (const [b, out] of outputs) {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  await bundle(b, out, "src/background/index.ts", "background.js", "es");
  await bundle(b, out, "src/content/index.ts", "content.js", "iife");
  await bundle(b, out, "src/panel/panel.ts", "panel.js", "iife");
  await bundle(b, out, "src/options/options.ts", "options.js", "iife");
  for (const f of ["panel/panel.html", "panel/panel.css", "options/options.html", "options/options.css"]) {
    if (existsSync(join(here, "src", f))) cpSync(join(here, "src", f), join(out, f.split("/")[1]));
  }
  writeFileSync(join(out, "manifest.json"), `${JSON.stringify(manifestFor(b, base), null, 2)}\n`);
}

if (flag("--tests")) {
  const dir = join(here, "tests", "dist");
  rmSync(dir, { recursive: true, force: true });
  await build({
    configFile: false,
    root: here,
    logLevel: "warn",
    build: { outDir: dir, emptyOutDir: true, minify: false, target: "es2023", lib: { entry: join(here, "src/content/markdown.ts"), formats: ["es"], fileName: () => "markdown.js" } },
  });
}
for (const [b, out] of outputs) console.log(`built ${out} (${b})${daemon === DEFAULT_DAEMON ? "" : ` (test build for ${daemon})`}`);
