#!/usr/bin/env python3
"""The brand's own test (brand.md section 8): the children of every copy of the mark are
the block in docs/specs/brand.md section 1.1, byte for byte. No network, no root.

Copies checked: web/src/brand/mark.ts (the string the component renders), web/src/brand/SiMark.tsx
(renders that string), web/public/si-mark.svg, and scripts/icons/si-mark-tile.svg when it
exists (the mark inside the icon tile). Run from the theme worktree root:

    python3 scripts/test-brand.py
"""
import os, re, sys

ROOT = os.getcwd()
SPEC = os.path.join(ROOT, "docs", "specs", "brand.md")
MARK_TS = os.path.join(ROOT, "web", "src", "brand", "mark.ts")
COMPONENT = os.path.join(ROOT, "web", "src", "brand", "SiMark.tsx")
MARK_SVG = os.path.join(ROOT, "web", "public", "si-mark.svg")
TILE_SVG = os.path.join(ROOT, "scripts", "icons", "si-mark-tile.svg")


def inner_svg(text):
    m = re.search(r"<svg\b[^>]*>(.*?)</svg>", text, re.S)
    return m.group(1).strip() if m else None


def main():
    spec = open(SPEC, encoding="utf-8").read()
    block = re.search(r"```svg\s*\n(.*?)\n```", spec, re.S)
    if not block:
        raise SystemExit("no svg block in docs/specs/brand.md")
    want = inner_svg(block.group(1))
    if not want:
        raise SystemExit("the svg block in brand.md has no children")
    wrapper = re.search(r"<svg\b[^>]*>", block.group(1)).group(0)

    results = {}

    ts = open(MARK_TS, encoding="utf-8").read()
    m = re.search(r"MARK_CHILDREN\s*=\s*`(.*?)`;", ts, re.S)
    results["mark.ts holds the children exactly"] = bool(m) and m.group(1) == want

    svg = open(MARK_SVG, encoding="utf-8").read()
    results["web/public/si-mark.svg holds the children exactly"] = inner_svg(svg) == want
    results["si-mark.svg has the namespace and viewBox 0 0 64 64"] = (
        'xmlns="http://www.w3.org/2000/svg"' in svg and 'viewBox="0 0 64 64"' in svg
    )

    comp = open(COMPONENT, encoding="utf-8").read()
    results["SiMark.tsx renders MARK_CHILDREN and copies no path"] = (
        "MARK_CHILDREN" in comp
        and "dangerouslySetInnerHTML" in comp
        and "<path" not in comp
        and "<circle" not in comp
    )

    if os.path.exists(TILE_SVG):
        tile = open(TILE_SVG, encoding="utf-8").read()
        g = re.search(r'<g id="mark"[^>]*>(.*?)</g>', tile, re.S)
        results["scripts/icons/si-mark-tile.svg holds the children exactly"] = bool(g) and g.group(1).strip() == want

    for name, good in results.items():
        print(f"{'PASS' if good else 'FAIL'} {name}")
    good = all(results.values())
    print(f"BRAND {'OK' if good else 'FAILED'}")
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
