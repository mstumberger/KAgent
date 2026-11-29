#!/usr/bin/env python3
"""Generate the OCR test set: images, exact expected texts and a manifest.

    python3 gen.py [--out DIR] [--seed N]

Needs Pillow and numpy. Fonts are the ones installed on the machine (FONTS below).
Everything is invented text; nothing is captured from a real screen.
"""
import argparse, hashlib, json, random, re
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import corpus as C

F = "/usr/share/fonts/truetype/"
FONTS = {
    "mono": F + "hack/Hack-Regular.ttf", "mono-bold": F + "hack/Hack-Bold.ttf",
    "mono2": F + "dejavu/DejaVuSansMono.ttf",
    "sans": F + "noto/NotoSans-Regular.ttf", "sans-bold": F + "noto/NotoSans-Bold.ttf",
    "sans2": "/home/virus/.fonts/Roboto-Regular.ttf", "sans3": F + "dejavu/DejaVuSans.ttf",
    "serif": F + "liberation/LiberationSerif-Regular.ttf", "serif-bold": F + "liberation/LiberationSerif-Bold.ttf",
    "serif2": F + "noto/NotoSerif-Regular.ttf", "serif3": F + "dejavu/DejaVuSerif.ttf",
}
THEMES = {
    "dark": dict(bg=(30, 30, 34), fg=(212, 212, 212), dim=(110, 114, 120), accent=(86, 156, 214), panel=(45, 45, 52), line=(80, 80, 88), ok=(106, 190, 120)),
    "light": dict(bg=(250, 250, 250), fg=(32, 33, 36), dim=(140, 144, 150), accent=(26, 92, 190), panel=(236, 238, 242), line=(190, 194, 200), ok=(30, 130, 60)),
}
KEYWORDS = set("use fn let mut for in if else return struct impl Self pub def while import from as const export function class".split())


def font(name, px):
    return ImageFont.truetype(FONTS[name], px)


def wrap(text, fnt, width):
    lines, cur = [], ""
    for w in text.split():
        t = (cur + " " + w).strip()
        if fnt.getlength(t) <= width or not cur:
            cur = t
        else:
            lines.append(cur); cur = w
    return lines + ([cur] if cur else [])


def canvas(w, h, color):
    im = Image.new("RGB", (w, h), color)
    return im, ImageDraw.Draw(im)


def terminal(rng, theme, px, n):
    t = THEMES[theme]; f = font("mono", px); lh = int(px * 1.45)
    start = rng.randrange(0, len(C.TERM_LINES) - n)
    lines = C.TERM_LINES[start:start + n]
    w = 20 + int(max(f.getlength(l) for l in lines)) + 30
    im, d = canvas(max(w, 520), lh * n + 36, t["bg"])
    for i, l in enumerate(lines):
        d.text((14, 16 + i * lh), l, font=f, fill=t["ok"] if l.startswith("$") else t["fg"])
    return im, lines, dict(font="mono", px=px)


def ide(rng, theme, px):
    t = THEMES[theme]; f = font("mono", px); lh = int(px * 1.5)
    code = rng.choice(C.CODE); cw = f.getlength("0")
    im, d = canvas(int(cw * (max(len(l) for l in code) + 4)) + 70, lh * len(code) + 30, t["bg"])
    d.rectangle([0, 0, 46, im.height], fill=t["panel"])
    out = []
    for i, l in enumerate(code):
        y = 14 + i * lh
        d.text((38 - f.getlength(str(i + 1)), y), str(i + 1), font=f, fill=t["dim"])
        x = 58
        for tok in re.findall(r"\s+|\w+|[^\w\s]", l):
            col = t["accent"] if tok in KEYWORDS else (t["ok"] if tok.startswith('"') else t["fg"])
            d.text((x, y), tok, font=f, fill=col); x += f.getlength(tok)
        out.append((str(i + 1) + " " + l).strip())
    return im, out, dict(font="mono", px=px)


def browser(rng, theme, px):
    t = THEMES[theme]; h1 = font("sans-bold", px + 14); f = font("sans", px); fu = font("sans", px - 2)
    url = "https://example.org/docs/" + rng.choice(["guide", "setup", "notes"])
    head = rng.choice(["Getting started", "Release notes", "Frequently asked questions", "Backup and restore"])
    paras = [rng.choice(C.EN) + " " + rng.choice(C.EN) for _ in range(2)]
    link, btn = "Read the full documentation", "Download"
    im, d = canvas(900, 460, t["bg"])
    d.rectangle([0, 0, 900, 44], fill=t["panel"])
    d.rounded_rectangle([60, 8, 840, 36], 12, fill=t["bg"], outline=t["line"])
    d.text((78, 13), url, font=fu, fill=t["fg"])
    y = 70; d.text((60, y), head, font=h1, fill=t["fg"]); y += int(px * 3.1)
    out = [url, head]
    for p in paras:
        for l in wrap(p, f, 780):
            d.text((60, y), l, font=f, fill=t["fg"]); y += int(px * 1.6)
        out += [p]; y += 10
    d.text((60, y), link, font=f, fill=t["accent"]); y += int(px * 2.6)
    d.rounded_rectangle([60, y, 60 + f.getlength(btn) + 40, y + px * 2.4], 6, fill=t["accent"])
    d.text((80, y + px * 0.6), btn, font=f, fill=(255, 255, 255))
    return im, out + [link, btn], dict(font="sans", px=px)


def dialog(rng, theme, px):
    t = THEMES[theme]; f = font("sans2", px); fb = font("sans-bold", px)
    title, labels = rng.choice(C.DIALOG_LABELS)
    values = ["On", "Off", "Auto", "30", "Default", "Yes"]
    im, d = canvas(560, 70 + len(labels) * (px * 2.6).__int__() + 80, t["panel"])
    d.rectangle([0, 0, 560, 38], fill=t["bg"]); d.text((16, 9), title + " settings", font=fb, fill=t["fg"])
    out = [title + " settings"]; y = 60
    for l in labels:
        d.rectangle([20, y + 2, 20 + px, y + 2 + px], outline=t["line"], width=2)
        d.text((30 + px, y), l, font=f, fill=t["fg"])
        v = rng.choice(values); d.text((560 - 40 - f.getlength(v), y), v, font=f, fill=t["dim"])
        out.append(l + " " + v); y += int(px * 2.6)
    y += 14
    for i, b in enumerate(["Cancel", "OK"]):
        x0 = 560 - 20 - (i + 1) * 100 - i * 10
        d.rounded_rectangle([x0, y, x0 + 100, y + px * 2.2], 5, fill=t["accent"] if b == "OK" else t["bg"], outline=t["line"])
        d.text((x0 + 50 - f.getlength(b) / 2, y + px * 0.5), b, font=f, fill=(255, 255, 255) if b == "OK" else t["fg"])
    out.append("OK Cancel")
    return im, out, dict(font="sans2", px=px)


def smallui(rng, theme, px, idx):
    t = THEMES[theme]; fn = ["sans", "sans2", "sans3"][idx % 3]; f = font(fn, px)
    items = C.SMALL_UI[idx % len(C.SMALL_UI)]
    lh = int(px * 2.0)
    im, d = canvas(max(260, int(max(f.getlength(i) for i in items)) + 60), lh * len(items) + 20, t["panel"])
    for i, l in enumerate(items):
        d.text((24, 12 + i * lh), l, font=f, fill=t["fg"])
    return im, list(items), dict(font=fn, px=px)


def slovenian(rng, theme, fn, px, n):
    t = THEMES[theme]; f = font(fn, px); text = " ".join(rng.sample(C.SL, n))
    lines = wrap(text, f, 640); lh = int(px * 1.6)
    im, d = canvas(700, lh * len(lines) + 40, t["bg"])
    for i, l in enumerate(lines):
        d.text((30, 20 + i * lh), l, font=f, fill=t["fg"])
    return im, [text], dict(font=fn, px=px, lang="sl")


def table(rng, theme, idx, px):
    t = THEMES[theme]; rows = C.TABLES[idx % len(C.TABLES)]; f = font("sans", px); fb = font("sans-bold", px)
    cw = [int(max(f.getlength(r[c]) for r in rows)) + 44 for c in range(len(rows[0]))]
    rh = int(px * 2.4); W = sum(cw) + 40
    im, d = canvas(W, rh * len(rows) + 40, t["bg"]); bordered = idx < 2
    for r, row in enumerate(rows):
        x = 20
        for c, cell in enumerate(row):
            ff = fb if r == 0 else f; tw = ff.getlength(cell)
            tx = x + cw[c] - 14 - tw if (c > 0 and re.fullmatch(r"[\d.,]+[dD]?", cell)) else x + 14
            d.text((tx, 20 + r * rh + px * 0.55), cell, font=ff, fill=t["fg"])
            if bordered:
                d.rectangle([x, 20 + r * rh, x + cw[c], 20 + (r + 1) * rh], outline=t["line"])
            x += cw[c]
        if not bordered and r == 0:
            d.line([20, 20 + rh, W - 20, 20 + rh], fill=t["line"], width=2)
    return im, [" ".join(r) for r in rows], dict(font="sans", px=px, table=rows, lang="sl" if idx in (1, 3) else "en")


def twocol(rng, theme, fn, px, lang):
    t = THEMES[theme]; f = font(fn, px); pool = C.SL if lang == "sl" else C.EN
    cols = [" ".join(rng.sample(pool, 4)) for _ in range(2)]; lh = int(px * 1.55); cwid = 400
    wr = [wrap(c, f, cwid) for c in cols]; n = max(map(len, wr))
    im, d = canvas(2 * cwid + 120, lh * n + 50, t["bg"])
    for ci, ls in enumerate(wr):
        for i, l in enumerate(ls):
            d.text((40 + ci * (cwid + 40), 25 + i * lh), l, font=f, fill=t["fg"])
    return im, cols, dict(font=fn, px=px, lang=lang)


def paper(rng, dpi, fn, lang, nsent=3, width_in=6.5, pt=10):
    px = round(pt / 72 * dpi); f = font(fn, px); pool = C.SL if lang == "sl" else C.EN
    text = " ".join(rng.sample(pool, nsent)); W = int(width_in * dpi)
    lines = wrap(text, f, W - int(dpi * 0.8)); lh = int(px * 1.45); m = int(dpi * 0.4)
    im, d = canvas(W, lh * len(lines) + 2 * m, (244, 241, 232))
    for i, l in enumerate(lines):
        d.text((m, m + i * lh), l, font=f, fill=(25, 25, 28))
    return im, [text], dict(font=fn, px=px, dpi=dpi, lang=lang)


def noise(im, nrng, sigma):
    a = np.asarray(im).astype(np.float32) + nrng.normal(0, sigma, (im.height, im.width, 1))
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def shade(im, lo, hi, angle):
    h, w = im.height, im.width
    yy, xx = np.mgrid[0:h, 0:w]
    g = (xx * np.cos(angle) + yy * np.sin(angle)); g = (g - g.min()) / (g.max() - g.min())
    m = (lo + (hi - lo) * g)[..., None]
    return Image.fromarray(np.clip(np.asarray(im).astype(np.float32) * m, 0, 255).astype(np.uint8))


def scan(im, rng, nrng, dpi):
    im = im.rotate(rng.uniform(-1.3, 1.3), resample=Image.BICUBIC, expand=True, fillcolor=(244, 241, 232))
    im = im.filter(ImageFilter.GaussianBlur(0.9 if dpi >= 300 else 0.6))
    im = shade(im, 0.88, 1.0, rng.uniform(0, 6.28)); return noise(im, nrng, 7)


def photo(page, rng, nrng):
    W, H = int(page.width * 1.25), int(page.height * 1.25 + 240)
    bg = np.full((H, W, 3), (70, 52, 40), np.float32) + nrng.normal(0, 6, (H, W, 1))
    bgim = Image.fromarray(np.clip(bg, 0, 255).astype(np.uint8))
    bgim.paste(page, ((W - page.width) // 2, (H - page.height) // 2))
    j = lambda: rng.uniform(0.02, 0.07)
    q = [(j() * W, j() * H), (j() * W, H - j() * H), (W - j() * W, H - j() * H), (W - j() * W, j() * H)]
    src = [(0, 0), (0, H), (W, H), (W, 0)]
    A, B = [], []
    for (x, y), (u, v) in zip(q, src):
        A += [[x, y, 1, 0, 0, 0, -u * x, -u * y], [0, 0, 0, x, y, 1, -v * x, -v * y]]; B += [u, v]
    co = np.linalg.solve(np.array(A, np.float64), np.array(B, np.float64))
    im = bgim.transform((W, H), Image.PERSPECTIVE, tuple(co), Image.BICUBIC)
    im = im.filter(ImageFilter.GaussianBlur(1.1))
    im = shade(im, 0.5, 1.05, rng.uniform(0, 6.28)); im = noise(im, nrng, 5)
    return im.resize((W * 3 // 4, H * 3 // 4), Image.LANCZOS)


def build(seed):
    rng = random.Random(seed); nrng = np.random.default_rng(seed)
    items = []  # (name, group, theme, screen, image, expected_lines, meta, ext, jpegq)
    def add(g, theme, screen, res, ext="png", q=None):
        im, exp, meta = res; items.append((f"{g}_{sum(1 for i in items if i[1] == g) + 1:02d}", g, theme, screen, im, exp, meta, ext, q))
    for th, px, n in [("dark", 13, 12), ("dark", 14, 16), ("dark", 13, 14), ("dark", 14, 10), ("light", 13, 12), ("light", 14, 15), ("light", 13, 11)]:
        add("terminal", th, True, terminal(rng, th, px, n))
    for th, px in [("dark", 13), ("dark", 14), ("dark", 13), ("dark", 14), ("light", 13), ("light", 14), ("light", 13)]:
        add("ide", th, True, ide(rng, th, px))
    for th, px in [("light", 16), ("light", 15), ("light", 16), ("dark", 16), ("dark", 15), ("dark", 16)]:
        add("browser", th, True, browser(rng, th, px))
    for th, px in [("light", 13), ("light", 14), ("light", 13), ("dark", 13), ("dark", 14), ("dark", 13)]:
        add("dialog", th, True, dialog(rng, th, px))
    k = 0
    for px in (11, 12, 13):
        for th in ("light", "dark", "light"):
            add("smallui", th, True, smallui(rng, th, px, k)); k += 1
    for th, fn, px, n in [("light", "sans", 15, 3), ("dark", "sans", 15, 3), ("light", "serif", 16, 3), ("dark", "mono", 14, 2),
                          ("light", "sans2", 13, 3), ("dark", "sans3", 13, 3), ("light", "serif2", 15, 4), ("light", "sans", 14, 2)]:
        add("slovenian", th, False, slovenian(rng, th, fn, px, n))
    for i, th in enumerate(["light", "dark", "light", "dark"]):
        add("table", th, False, table(rng, th, i, 14))
    for th, fn, lang in [("light", "serif", "en"), ("light", "serif2", "sl"), ("dark", "sans2", "en")]:
        add("twocol", th, False, twocol(rng, th, fn, 15, lang))
    for dpi in (150, 300):
        for fn, lang in [("serif", "en"), ("serif2", "sl"), ("sans", "sl"), ("serif3", "en")]:
            im, exp, meta = paper(rng, dpi, fn, lang); im = scan(im, rng, nrng, dpi)
            add(f"scan{dpi}", "paper", False, (im, exp, meta), "jpg", rng.choice([55, 65, 75]))
    for fn, lang in [("serif", "en"), ("serif2", "sl"), ("sans", "sl"), ("serif3", "en")]:
        im, exp, meta = paper(rng, 200, fn, lang, 3, 5.5, 12)
        add("photo", "paper", False, (photo(im, rng, nrng), exp, meta), "jpg", 70)
    return items


def norm(s):
    import unicodedata
    return re.sub(r"\s+", " ", unicodedata.normalize("NFC", s)).strip()


def main():
    ap = argparse.ArgumentParser(); here = Path(__file__).parent
    ap.add_argument("--out", default=str(here)); ap.add_argument("--seed", type=int, default=20261129)
    a = ap.parse_args(); out = Path(a.out); (out / "images").mkdir(parents=True, exist_ok=True); (out / "expected").mkdir(exist_ok=True)
    man = []
    for name, g, theme, screen, im, exp, meta, ext, q in build(a.seed):
        p = out / "images" / f"{name}.{ext}"
        im.save(p, quality=q, subsampling=0) if ext == "jpg" else im.save(p, optimize=True)
        text = "\n".join(exp); (out / "expected" / f"{name}.txt").write_text(text + "\n", encoding="utf-8")
        man.append(dict(name=name, group=g, theme=theme, screen_text=screen, file=f"images/{p.name}", expected=f"expected/{name}.txt",
                        size=list(im.size), sha256=hashlib.sha256(p.read_bytes()).hexdigest(), **{"lang": "en", **meta}))
    (out / "manifest.json").write_text(json.dumps(dict(seed=a.seed, fonts=FONTS, images=man), indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(len(man), "images")


if __name__ == "__main__":
    main()
