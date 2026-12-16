// Writes dist/build.json: the commit the web files were built from and whether what they are made from was clean
// (docs/specs/install.md section 3; the programs name theirs in `--version`). Runs after `vite build`; no dependency, it calls git.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
function git(args) {
  try {
    return execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
}
const commit = git(["rev-parse", "--short=12", "HEAD"]) || "unknown";
const changed = git(["status", "--porcelain", "--", "web/src", "web/index.html", "web/package.json", "web/pnpm-lock.yaml", "web/vite.config.ts", "web/public"]);
// No git, or a status that cannot be read: not known to be clean.
const dirty = changed === null || changed !== "";
writeFileSync(resolve(root, "web/dist/build.json"), JSON.stringify({ commit, dirty }) + "\n");
