# ocr-bench

A repeatable comparison of OCR engines on a generated test set (stage O0 of the local OCR work; results and
the decision are in `docs/specs/ocr.md`). The harness is Python and is NOT part of KAgent: it needs a scratch
virtual environment and downloads models. Nothing here runs in the daemon.

## Files

| File | What |
|---|---|
| `gen.py`, `corpus.py` | the generator: 62 images and their exact expected texts, from a seed |
| `images/`, `expected/`, `manifest.json` | the generated set (seed 20261129), with SHA-256 of every image |
| `engines.py` | one runner per engine, each through its own official runner |
| `run.py` | run one engine on one pinned CPU core: 1 warm-up read + 3 timed reads per image |
| `score.py` | CER, WER, order-free WER, hallucinated lines, table score, time; prints markdown tables |
| `results/` | raw outputs of every engine (`<engine>.json`) and `summary.json` |

## Rerun

The scratch folder is `~/.cache/kagent-ocr-bench` (not `/tmp`; override with `OCR_BENCH_HOME`).

```bash
S=~/.cache/kagent-ocr-bench; mkdir -p $S/tessdata $S/liteparse-models; cd $S
# pip is not in python3-venv here: make the venv without pip, then add pip from its wheel (see docs/specs/ocr.md)
python3 -m venv --without-pip venv
# ... install pip into it, then:
./venv/bin/pip install pillow numpy rapidfuzz psutil onnxruntime liteparse rapidocr
# Tesseract best models (tesseract itself comes from the distribution)
for l in eng slv; do curl -sL -o tessdata/$l.traineddata https://github.com/tesseract-ocr/tessdata_best/raw/main/$l.traineddata; done
# OCRia-nano-1 (downloads the weights and an ONNX Runtime into LITEPARSE_MODEL_DIR; read the licence it prints)
LITEPARSE_MODEL_DIR=$S/liteparse-models ./venv/bin/python -I -c "from liteparse import models; models.pull('ocria-nano')"

B=/path/to/KAgent/scripts/ocr-bench
./venv/bin/python -I $B/gen.py                    # only to regenerate; the committed set is the reference
for e in tess tess_both tess_psm6 tess_x2 ocria ocria_md rapid_small rapid_tiny; do ./venv/bin/python -I $B/run.py $e --cpu 5; done
./venv/bin/python -I $B/score.py
```

`run.py` is resumable (finished images are skipped) and pins itself to one core with `sched_setaffinity`
(`--cpu N`; pick a core that is idle). Timings depend on the machine and on its load.

To delete everything the bench created: `rm -rf ~/.cache/kagent-ocr-bench`.

## Test set

62 images, all invented text. Groups: terminal (7), ide (7), browser (6), dialog (6), smallui (9: 11, 12 and 13 px),
slovenian (8), table (4), twocol (3), scan150 (4), scan300 (4), photo (4). Screen groups are rendered with Pillow from
fonts installed on the machine (see `manifest.json`); the scans are rotated, blurred, noisy, shaded and JPEG-compressed;
the photos have a perspective warp and uneven light. `expected/<name>.txt` is the exact text in reading order (an IDE
image includes its line numbers; a two-column image lists column one, then column two).
