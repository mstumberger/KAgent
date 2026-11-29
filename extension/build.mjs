#!/usr/bin/env node
// Builds the extension into extension/dist (docs/specs/extension.md section 8.2) with what web/ already has: Vite (its JavaScript API) for
// the bundles and tsc for the type check. Nothing is installed and nothing is downloaded.
//
//   node extension/build.mjs [--out <dir>] [--daemon <origin>] [--host <origin>] [--check] [--tests]
//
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
const out = resolve(value("--out", join(here, "dist")));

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

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

/** One bundle: `entry` into `out/<file>`, as a module (the worker) or a classic script (everything else). */
async function bundle(entry, file, format) {
  if (!existsSync(join(here, entry))) return;
  await build({
    configFile: false,
    root: here,
    logLevel: "warn",
    define: { __DAEMON__: JSON.stringify(daemon) },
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
await bundle("src/background/index.ts", "background.js", "es");
await bundle("src/content/index.ts", "content.js", "iife");
await bundle("src/panel/panel.ts", "panel.js", "iife");
await bundle("src/options/options.ts", "options.js", "iife");
for (const f of ["panel/panel.html", "panel/panel.css", "options/options.html", "options/options.css"]) {
  if (existsSync(join(here, "src", f))) cpSync(join(here, "src", f), join(out, f.split("/")[1]));
}

const manifest = JSON.parse(readFileSync(join(here, "manifest.json"), "utf8"));
for (const extra of [daemon !== DEFAULT_DAEMON ? daemon : "", value("--host", "")]) {
  if (!extra) continue;
  if (!/^http:\/\/127\.0\.0\.1:\d{2,5}$/.test(extra)) throw new Error("--daemon and --host are http://127.0.0.1:<port>");
  manifest.host_permissions = [...manifest.host_permissions, `${extra}/*`];
}
writeFileSync(join(out, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);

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
console.log(`built ${out}${daemon === DEFAULT_DAEMON ? "" : ` (test build for ${daemon})`}`);
