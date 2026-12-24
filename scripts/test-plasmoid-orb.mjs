// The Plasma widget's orb rules (plasmoid/org.kde.kagent.voice/contents/ui/orb.js): pure JavaScript, no Plasma needed:
//   node scripts/test-plasmoid-orb.mjs
// The file's text is read, its `.pragma library` line dropped, and what is left runs in an empty node:vm context: what runs is what the widget ships.
import { readFileSync } from "node:fs";
import vm from "node:vm";

const text = readFileSync(new URL("../plasmoid/org.kde.kagent.voice/contents/ui/orb.js", import.meta.url), "utf8");
const body = text.split("\n").filter((l) => l.trim() !== ".pragma library").join("\n");
const ctx = vm.createContext({});
vm.runInContext(body, ctx);
const O = ctx;

let failed = 0, total = 0;
const check = (name, ok, more = "") => {
  total++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${more}`);
  if (!ok) failed++;
};
const near = (a, b) => Math.abs(a - b) < 1e-9;

check("the file starts with .pragma library", text.startsWith(".pragma library"));
check("smoothLevel rises half way in one tick", near(O.smoothLevel(0, [{ rms: 0.8 }]), 0.4));
check("smoothLevel falls slowly", near(O.smoothLevel(0.5, []), 0.5 - 0.5 * 0.12) && near(O.smoothLevel(1, [{ rms: 0 }]), 0.88));
check("smoothLevel ignores NaN and negative rms", O.smoothLevel(0, [{ rms: NaN }, { rms: -3 }, {}]) === 0 && O.smoothLevel(NaN, null) === 0);
check("smoothLevel stays within 0 and 1", O.smoothLevel(0.9, [{ rms: 50 }]) <= 1 && O.smoothLevel(5, []) <= 1 && O.smoothLevel(-1, []) >= 0);
check("smoothLevel takes the highest rms of the frames", near(O.smoothLevel(0, [{ rms: 0.2 }, { rms: 0.6 }, { rms: 0.1 }]), 0.3));
check("whoOf takes the newest frame", O.whoOf([{ who: "user" }, { who: "assistant" }], "user") === "assistant");
check("whoOf keeps the last speaker when no frame came", O.whoOf([], "user") === "user" && O.whoOf(null, "assistant") === "assistant" && O.whoOf([], "x") === "");
check("whoOf ignores a speaker it does not know", O.whoOf([{ who: "<b>x</b>" }], "user") === "user");
const ring = O.ringValues([{ v: 0.1 }, { v: 0.2 }, { v: 0.3 }], 5);
check("ringValues always returns n values", ring.length === 5 && O.ringValues(null, 48).length === 48 && O.ringValues(Array(300).fill({ v: 1 }), 48).length === 48);
check("ringValues puts the newest last", near(ring[4], 0.3) && near(O.ringValues([1, 2, 3].map((v) => ({ v: v / 10 })), 2)[0], 0.2));
check("ringValues pads silence with zeros", ring[0] === 0 && ring[1] === 0 && near(ring[2], 0.1));
check("ringValues clamps a value out of range", O.ringValues([{ v: 9 }, { v: -1 }, { v: NaN }], 3).join() === "1,0,0");
check("radius never leaves room smaller than the corona", [0, 0.5, 1].every((l) => [0, 0.05, 0.5].every((b) => O.radius(200, l, b) <= 200 / 2 - 200 * 0.17 + 1e-9)));
check("radius follows the loudness", O.radius(200, 1, 0) > O.radius(200, 0, 0));
check("breath is 0 with reduced motion", O.breath(1.3, "speaking", true) === 0);
check("breath is larger while listening or speaking", Math.abs(O.breath(0.7, "listening", false)) > Math.abs(O.breath(0.7, "idle", false)));
check("colorKey approval wins over the speaker", O.colorKey("approval", "user") === "approval");
check("colorKey offline wins over everything", O.colorKey("offline", "assistant") === "offline" && O.colorKey("offline", "") === "offline");
check("colorKey follows the speaker, else idle", O.colorKey("speaking", "assistant") === "assistant" && O.colorKey("listening", "user") === "user" && O.colorKey("idle", "") === "idle");

console.log(`${total - failed}/${total} checks`);
process.exit(failed ? 1 : 0);
