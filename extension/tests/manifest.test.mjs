#!/usr/bin/env node
// The manifest and the built files, checked against docs/specs/extension.md sections 2, 8.1 and 12.3: the permissions are exactly the four, the
// only host is the daemon, no content script is declared, the CSP is strict, the Chrome id is the fixed one, the Firefox manifest has its
// event page and gecko settings and no Chrome-only key, and no built file reaches for remote code, `eval` or `innerHTML`. The sources call
// the extension API only through src/shared/ext.ts.
//   node extension/tests/manifest.test.mjs [--out <dir of a build>]   (builds Chrome and Firefox into temp folders by default)

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const given = process.argv.includes("--out") ? process.argv[process.argv.indexOf("--out") + 1] : null;
const temp = given ? null : mkdtempSync(join(tmpdir(), "kagent-ext-manifest-"));
/** [browser, folder] of each build to check. A given build says which browser it is by its manifest. */
const builds = [];
if (given) {
  builds.push([JSON.parse(readFileSync(join(given, "manifest.json"), "utf8")).browser_specific_settings ? "firefox" : "chrome", given]);
} else {
  for (const b of ["chrome", "firefox"]) {
    const out = join(temp, b);
    const r = spawnSync("node", [join(here, "..", "build.mjs"), "--browser", b, "--out", out], { stdio: "inherit" });
    if (r.status !== 0) {
      rmSync(temp, { recursive: true, force: true });
      process.exit(1);
    }
    builds.push([b, out]);
  }
}

let failed = 0;
let passed = 0;
function check(name, ok, detail = "") {
  if (ok) passed += 1;
  else {
    failed += 1;
    console.error(`FAIL ${name} ${detail}`);
  }
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

for (const [browser, dir] of builds) {
  const at = failed;
  const m = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
  check("manifest v3", m.manifest_version === 3);
  check("permissions are exactly the four", same([...m.permissions].sort(), ["activeTab", "contextMenus", "scripting", "storage"]), JSON.stringify(m.permissions));
  const hosts = m.host_permissions;
  const test = hosts.length === 2;
  check("the only host is the daemon", hosts[0] === "http://127.0.0.1:7878/*" && (hosts.length === 1 || (test && /^http:\/\/127\.0\.0\.1:\d{2,5}\/\*$/.test(hosts[1]))), JSON.stringify(hosts));
  for (const k of ["content_scripts", "web_accessible_resources", "externally_connectable", "optional_permissions", "optional_host_permissions", "declarative_net_request", "devtools_page", "chrome_url_overrides", "side_panel", "sandbox"]) {
    check(`no ${k}`, !(k in m));
  }
  check("no <all_urls> or wildcard host anywhere", !/<all_urls>|\*:\/\/|https?:\/\/\*/.test(JSON.stringify(m)));
  check("the csp is strict", m.content_security_policy?.extension_pages === "script-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
  check("one command, the action", same(Object.keys(m.commands ?? {}), ["_execute_action"]) && m.commands._execute_action.suggested_key.default === "Alt+Shift+K");
  check("no `tabs` permission and no history", !m.permissions.includes("tabs") && !m.permissions.includes("history"));

  if (browser === "chrome") {
    const source = JSON.parse(readFileSync(join(here, "..", "manifest.json"), "utf8"));
    if (hosts.length === 1) check("chrome: the built manifest is extension/manifest.json", same(m, source));
    for (const f of readdirSync(dir).filter((n) => n.endsWith(".js"))) {
      // Code lines only (comments may say "the browser"): the Chrome build never reads a `browser` global, which a page could stand in for.
      const code = readFileSync(join(dir, f), "utf8").split("\n").filter((l) => !/^\s*(\/\/|\/\*|\*)/.test(l));
      const reads = code.filter((l) => /\bbrowser\b/.test(l));
      check(`chrome: ${f} reads no browser global`, reads.length === 0, reads.join(" | "));
    }
    check("the service worker is a module", m.background?.service_worker === "background.js" && m.background?.type === "module" && !m.background?.scripts);
    // The fixed id: the first 16 bytes of the SHA-256 of the DER key, hex, 0-f as a-p.
    const der = Buffer.from(m.key, "base64");
    const id = [...createHash("sha256").update(der).digest("hex").slice(0, 32)].map((c) => String.fromCharCode(97 + Number.parseInt(c, 16))).join("");
    check("the id is the fixed one", id === "fgpnachakbdlgiicefchelmchkodhplg", id);
    check("the key is a public key (no private block)", !/PRIVATE/.test(JSON.stringify(m)) && der.length > 200 && der.length < 600);
  } else {
    check("firefox: the background is an event page module, no service worker", same(m.background, { scripts: ["background.js"], type: "module" }), JSON.stringify(m.background));
    check("firefox: no key and no minimum_chrome_version", !("key" in m) && !("minimum_chrome_version" in m));
    const g = m.browser_specific_settings?.gecko;
    check("firefox: the gecko id", g?.id === "send-to-kagent@kagent.local" && /^[a-zA-Z0-9-._]*@[a-zA-Z0-9-._]+$/.test(g.id) && g.id.length <= 80, JSON.stringify(g));
    check("firefox: strict_min_version 140.0", g?.strict_min_version === "140.0");
    check("firefox: data_collection_permissions says what is sent", same(g?.data_collection_permissions, { required: ["websiteContent"] }), JSON.stringify(g?.data_collection_permissions));
    check("firefox: only the gecko settings", same(Object.keys(m.browser_specific_settings), ["gecko"]));
  }
  for (const f of readdirSync(dir).filter((n) => /\.(js|html)$/.test(n))) {
    const text = readFileSync(join(dir, f), "utf8");
    check(`${f}: no eval, Function or document.write`, !/\beval\s*\(|new\s+Function\s*\(|document\.write\s*\(|importScripts\s*\(/.test(text));
    check(`${f}: no innerHTML, outerHTML or insertAdjacentHTML`, !/\.(innerHTML|outerHTML)\s*=|insertAdjacentHTML/.test(text));
    const urls = (text.match(/https?:\/\/[^\s"'`)]+/g) ?? []).filter((u) => !u.startsWith("http://127.0.0.1:"));
    check(`${f}: no remote address`, urls.length === 0, urls.join(" "));
    if (f.endsWith(".html")) check(`${f}: no inline script or handler`, !/<script(?![^>]*\ssrc=)|\son[a-z]+\s*=/i.test(text));
  }
  console.log(`${browser}: ${failed === at ? "ok" : "FAILED"} (${dir})`);
}
// The sources: the extension API only through the wrapper (section 12.4). A type (`chrome.tabs.Tab`) is not a call.
const src = join(here, "..", "src");
function walk(d) {
  return readdirSync(d).flatMap((n) => (statSync(join(d, n)).isDirectory() ? walk(join(d, n)) : [join(d, n)]));
}
for (const f of walk(src).filter((p) => p.endsWith(".ts") && !p.endsWith("chrome.d.ts") && !p.endsWith(join("shared", "ext.ts")))) {
  const calls = readFileSync(f, "utf8").match(/\b(chrome|browser)\.[a-z][A-Za-z]*\.[a-z]\w*/g) ?? [];
  check(`${f.slice(src.length + 1)}: the API only through ext.ts`, calls.length === 0, calls.join(" "));
}
if (temp) rmSync(temp, { recursive: true, force: true });
console.log(`manifest tests: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
