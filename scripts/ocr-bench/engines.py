"""One runner class per engine. Each exposes read(path, lang) -> dict(text=..., md=optional).

Every engine runs through its own official runner: the tesseract CLI, the
liteparse Python package (OCRia-nano-1) and the rapidocr package (PP-OCRv6).
"""
import os, subprocess, sys, tempfile
from pathlib import Path

SCRATCH = Path(os.environ.get("OCR_BENCH_HOME", Path.home() / ".cache" / "kagent-ocr-bench"))


def lines_from_boxes(boxes, txts):
    """Group recognised boxes into text lines: by vertical centre, then left to right."""
    items = []
    for b, t in zip(boxes, txts):
        ys = [p[1] for p in b]; xs = [p[0] for p in b]
        items.append(((min(ys) + max(ys)) / 2, max(ys) - min(ys), min(xs), t))
    items.sort(key=lambda i: i[0])
    rows, cur = [], []
    for it in items:
        if cur and abs(it[0] - cur[-1][0]) < 0.5 * min(it[1], cur[-1][1]):
            cur.append(it)
        else:
            if cur: rows.append(cur)
            cur = [it]
    if cur: rows.append(cur)
    return "\n".join(" ".join(i[3] for i in sorted(r, key=lambda i: i[2])) for r in rows)


class Tesseract:
    """variant: oracle = eng or slv by the image's language; both = slv+eng; x2 = oracle language, image upscaled 2x; psm6 = oracle language, page segmentation mode 6 (one uniform block, rows stay rows)."""
    def __init__(self, variant):
        self.variant = variant
        self.env = dict(os.environ, TESSDATA_PREFIX=str(SCRATCH / "tessdata"), OMP_THREAD_LIMIT="1", OMP_NUM_THREADS="1")
        self.tmp = Path(tempfile.mkdtemp(prefix="up", dir=SCRATCH))

    def version(self):
        return subprocess.run(["tesseract", "--version"], capture_output=True, text=True).stdout.splitlines()[0]

    def read(self, path, lang):
        l = {"oracle": {"en": "eng", "sl": "slv"}[lang], "x2": {"en": "eng", "sl": "slv"}[lang], "psm6": {"en": "eng", "sl": "slv"}[lang], "both": "slv+eng"}[self.variant]
        src = str(path)
        if self.variant == "x2":
            from PIL import Image
            im = Image.open(path).convert("RGB"); im = im.resize((im.width * 2, im.height * 2), Image.LANCZOS)
            src = str(self.tmp / "up.png"); im.save(src)
        extra = ["--psm", "6"] if self.variant == "psm6" else []
        r = subprocess.run(["tesseract", src, "stdout", "-l", l] + extra, capture_output=True, text=True, env=self.env, check=True)
        return dict(text=r.stdout)


def strip_markdown(md):
    """Markdown and table HTML to plain text: drop tags, table pipes and separator rows, heading marks, bold marks."""
    import re
    md = re.sub(r"</?(table|tr|td|th|thead|tbody)[^>]*>", " ", md)
    out = []
    for l in md.splitlines():
        if re.fullmatch(r"[\s|:-]*", l) and "-" in l:
            continue
        l = re.sub(r"^\s*#{1,6}\s+", "", l).replace("|", " ").replace("**", "")
        out.append(l)
    return "\n".join(out)


class Ocria:
    """mode text: LiteParse's spatial text; markdown: Markdown with layout blocks and tables (stripped to plain text for CER)."""
    def __init__(self, mode):
        os.environ["LITEPARSE_MODEL_DIR"] = str(SCRATCH / "liteparse-models")
        from liteparse import LiteParse
        self.mode = mode
        self.lp = LiteParse(ocr_backend="ocria-nano", output_format=mode, num_workers=1)

    def version(self):
        import importlib.metadata as m
        return "liteparse " + m.version("liteparse") + " + ocria-nano 1.0.0 (" + self.mode + ")"

    def read(self, path, lang):
        t = self.lp.parse(str(path)).text
        return dict(text=strip_markdown(t), md=t) if self.mode == "markdown" else dict(text=t)


class Rapid:
    def __init__(self, size):
        from rapidocr import RapidOCR, OCRVersion, ModelType
        mt = {"tiny": ModelType.TINY, "small": ModelType.SMALL}[size]
        self.e = RapidOCR(params={"Det.ocr_version": OCRVersion.PPOCRV6, "Det.model_type": mt,
                                  "Rec.ocr_version": OCRVersion.PPOCRV6, "Rec.model_type": mt,
                                  "EngineConfig.onnxruntime.intra_op_num_threads": 1,
                                  "EngineConfig.onnxruntime.inter_op_num_threads": 1})

    def version(self):
        import importlib.metadata as m
        return "rapidocr " + m.version("rapidocr") + " / onnxruntime " + m.version("onnxruntime")

    def read(self, path, lang):
        r = self.e(str(path))
        if r.txts is None:
            return dict(text="")
        return dict(text=lines_from_boxes(r.boxes, r.txts))


ENGINES = {
    "tess": lambda: Tesseract("oracle"), "tess_both": lambda: Tesseract("both"), "tess_x2": lambda: Tesseract("x2"), "tess_psm6": lambda: Tesseract("psm6"),
    "ocria": lambda: Ocria("text"), "ocria_md": lambda: Ocria("markdown"), "rapid_tiny": lambda: Rapid("tiny"), "rapid_small": lambda: Rapid("small"),
}
