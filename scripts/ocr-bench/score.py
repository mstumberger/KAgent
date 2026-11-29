#!/usr/bin/env python3
"""Score results/*.json against the expected texts; print markdown tables and write results/summary.json.

Normalisation (both sides): Unicode NFC, every run of whitespace becomes one space, trimmed.
Case, punctuation and diacritics are kept (a lost caron is an error).
CER = Levenshtein on characters / reference characters; WER = Levenshtein on whitespace tokens.
Group and overall figures are micro averages (sum of edits / sum of reference length).
Order-free WER (two columns): tokens sorted before comparing.
Hallucinated line: an output line of 4+ characters whose best partial match inside the expected text is under 60 of 100.
Table score: share of expected rows whose cells all appear, in order, as whole tokens on ONE output line (a pipe or a
markdown separator counts as nothing); cell recall is the share of cells found anywhere.
"""
import json, re, statistics, sys, unicodedata
from pathlib import Path
from rapidfuzz.distance import Levenshtein as L
from rapidfuzz import fuzz

here = Path(__file__).parent
man = json.loads((here / "manifest.json").read_text())
SCREEN = ("terminal", "ide", "browser", "dialog", "smallui")
DIA = "čšžČŠŽ"
GROUPS = ["terminal", "ide", "browser", "dialog", "smallui", "slovenian", "table", "twocol", "scan150", "scan300", "photo"]


def norm(s):
    return re.sub(r"\s+", " ", unicodedata.normalize("NFC", s)).strip()


def table_rows(out, rows):
    lines = [re.sub(r"[|]", " ", l) for l in out.splitlines() if not re.fullmatch(r"[\s|:-]*", l)]
    toks = [norm(l).split(" ") for l in lines]
    ok = 0; found = 0; total = 0
    alltoks = {t for tl in toks for t in tl}
    for row in rows:
        cells = [norm(c) for c in row]; total += len(cells); found += sum(1 for c in cells if c in alltoks)
        for tl in toks:
            pos = 0; hit = True
            for c in cells:
                try: pos = tl.index(c, pos) + 1
                except ValueError: hit = False; break
            if hit: ok += 1; break
    return ok, len(rows), found, total


def score_image(entry, r):
    ref = norm((here / entry["expected"]).read_text(encoding="utf-8")); hyp = norm(r["text"])
    rt, ht = ref.split(" "), hyp.split(" ") if hyp else []
    d = dict(ce=L.distance(ref, hyp), cn=len(ref), we=L.distance(rt, ht), wn=len(rt),
             woe=L.distance(sorted(rt), sorted(ht)), halu=0, time=r["median"])
    for line in r["text"].splitlines():
        n = norm(line)
        if len(n) >= 4 and fuzz.partial_ratio(n, ref) < 60: d["halu"] += 1
    d["halu_img"] = 1 if d["halu"] else 0
    d["dn"] = sum(ref.count(c) for c in DIA); d["de"] = sum(abs(ref.count(c) - hyp.count(c)) for c in DIA)
    if "table" in entry:
        d["trow"], d["trows"], d["tcell"], d["tcells"] = table_rows(r.get("md") or r["text"], entry["table"])
    return d


def agg(ds):
    s = lambda k: sum(d[k] for d in ds)
    o = dict(n=len(ds), cer=100 * s("ce") / s("cn"), wer=100 * s("we") / s("wn"), woe=100 * s("woe") / s("wn"),
             halu=100 * s("halu_img") / len(ds), time=statistics.mean(d["time"] for d in ds), tmax=max(d["time"] for d in ds))
    if s("dn"):
        o["dia"] = 100 * s("de") / s("dn")
    if any("trow" in d for d in ds):
        t = [d for d in ds if "trow" in d]; o["trow"] = 100 * sum(d["trow"] for d in t) / sum(d["trows"] for d in t)
        o["tcell"] = 100 * sum(d["tcell"] for d in t) / sum(d["tcells"] for d in t)
    return o


def main():
    summary = {}
    for f in sorted(p for p in (here / "results").glob("*.json") if p.name != "summary.json"):
        res = json.loads(f.read_text()); per = {}
        for e in man["images"]:
            if e["name"] in res["images"]: per[e["name"]] = (e, score_image(e, res["images"][e["name"]]))
        sets = {"overall": list(per.values()), "screen": [v for v in per.values() if v[0]["group"] in SCREEN],
                "slovenian": [v for v in per.values() if v[0]["group"] == "slovenian"],
                "sl_all": [v for v in per.values() if v[0]["lang"] == "sl"]}
        for g in GROUPS: sets[g] = [v for v in per.values() if v[0]["group"] == g]
        a = {k: agg([x[1] for x in v]) for k, v in sets.items() if v}
        summary[res["engine"]] = dict(version=res.get("version"), init_s=res.get("init_s"), peak_rss_mb=res.get("peak_rss_mb"),
                                      agg=a, images={k: v[1] for k, v in per.items()})
    (here / "results" / "summary.json").write_text(json.dumps(summary, indent=1))
    engines = list(summary)
    def table(title, key, fmt):
        print(f"\n### {title}\n\n| set | n | " + " | ".join(engines) + " |\n|---|---|" + "---|" * len(engines))
        for g in ["overall", "screen", "slovenian", "sl_all"] + GROUPS:
            row = [summary[e]["agg"].get(g, {}).get(key) for e in engines]
            if all(r is None for r in row): continue
            n = next(summary[e]["agg"][g]["n"] for e in engines if g in summary[e]["agg"])
            print(f"| {g} | {n} | " + " | ".join("-" if r is None else fmt % r for r in row) + " |")
    table("Character error rate (%)", "cer", "%.2f"); table("Word error rate (%)", "wer", "%.2f")
    table("Order-free word error rate (%)", "woe", "%.2f"); table("Images with a hallucinated line (%)", "halu", "%.0f")
    table("Seconds per image, one core (mean of medians)", "time", "%.2f"); table("Slowest image (s)", "tmax", "%.2f")
    table("Slovenian letters (c, s, z with caron, both cases) lost or added (% of those in the reference)", "dia", "%.1f")
    table("Table rows kept intact (%)", "trow", "%.0f"); table("Table cells found (%)", "tcell", "%.0f")
    print("\n| engine | version | init s | peak RSS MB |\n|---|---|---|---|")
    for e in engines: print(f"| {e} | {summary[e]['version']} | {summary[e]['init_s']} | {summary[e]['peak_rss_mb']} |")
    verdict(summary)


def verdict(summary):
    """The plan's pass rule: lower CER than the best Tesseract variant overall, on screen text and on Slovenian,
    and under 2 s per image on one core (mean of per-image medians; the slowest image is shown)."""
    tess = [e for e in summary if e.startswith("tess")]
    cands = [e for e in summary if not e.startswith("tess")]
    print("\n### Pass rule (baseline: the lowest CER of any Tesseract variant on that set)\n")
    print("| candidate | overall | screen text | Slovenian (8) | Slovenian (all 17) | mean s | slowest s | verdict |\n|---|---|---|---|---|---|---|---|")
    for c in cands:
        cells, ok = [], True
        for g in ("overall", "screen", "slovenian", "sl_all"):
            b = min(tess, key=lambda t: summary[t]["agg"][g]["cer"]); bv = summary[b]["agg"][g]["cer"]; cv = summary[c]["agg"][g]["cer"]
            cells.append(f"{cv:.2f} vs {bv:.2f} ({b})"); ok = ok and (cv < bv or g == "sl_all")
        a = summary[c]["agg"]["overall"]; ok = ok and a["time"] < 2.0
        print(f"| {c} | " + " | ".join(cells) + f" | {a['time']:.2f} | {a['tmax']:.2f} | {'PASS' if ok else 'FAIL'} |")


if __name__ == "__main__":
    main()
