# The Parquet reader of KAgent (docs/specs/datasets.md section 8). Shipped with KAgent and written by it into the job's own folder; never
# taken from a dataset. Run with `python -I` inside the strict sandbox (bwrap: no network, a memory cap, only the job's folder writable). It
# reads the mapped columns of one Parquet file in batches and writes one compact JSON object per row to the output file: {"i", "s", "t"?,
# "e"?}. A column that is missing or not a string column ends the run with exit 3 and one line naming it. It stops at the budgets the daemon
# gives: a row whose mapped cell is above the cell budget is dropped (the daemon's rule for JSON Lines), and at the row or the byte budget it
# stops cleanly with exit 4 and a last line "budget rows" or "budget bytes". The daemon reads the output again with its own bounds: what this
# script writes or says is data, never trusted.
#
# argv: input.parquet output.jsonl instruction solution tests|- explanation|- max_rows max_bytes max_cell
import json
import sys

KEYS = ("i", "s", "t", "e")
STOPPED = 4


def rows_out(batches, names, max_rows, max_bytes, max_cell, w):
    """Write the rows of `batches` (each a dict of column name to a list of values) to `w` within the budgets. Pure: no pyarrow, so it is
    tested with plain Python. Returns (written, dropped, the budget reached or None)."""
    written = dropped = size = 0
    for cols in batches:
        count = len(next(iter(cols.values()))) if cols else 0
        for r in range(count):
            row = {}
            too_big = False
            for key, n in zip(KEYS, names):
                if n is None:
                    continue
                v = cols[n][r]
                # The cell budget is checked before the row is built: such a row is dropped, as the daemon drops it.
                if isinstance(v, str) and len(v.encode("utf-8", "surrogatepass")) > max_cell:
                    too_big = True
                    break
                row[key] = v
            if too_big:
                dropped += 1
                continue
            if written >= max_rows:
                return written, dropped, "rows"
            line = json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n"
            b = len(line.encode("utf-8", "surrogatepass"))
            if size + b > max_bytes:
                return written, dropped, "bytes"
            w.write(line)
            written += 1
            size += b
    return written, dropped, None


def main():
    if len(sys.argv) != 10:
        print("the reader needs 9 arguments", file=sys.stderr)
        return 2
    import pyarrow.parquet as pq

    source, out = sys.argv[1], sys.argv[2]
    names = [None if c == "-" else c for c in sys.argv[3:7]]
    max_rows, max_bytes, max_cell = (int(x) for x in sys.argv[7:10])
    f = pq.ParquetFile(source)
    schema = f.schema_arrow
    for n in names:
        if n is None:
            continue
        i = schema.get_field_index(n)
        if i < 0:
            print("the column %s is not in the file" % json.dumps(n)[:200], file=sys.stderr)
            return 3
        kind = str(schema.field(i).type)
        if kind not in ("string", "large_string"):
            print("the column %s is %s, not text" % (json.dumps(n)[:200], kind[:40]), file=sys.stderr)
            return 3
    wanted = sorted(set(n for n in names if n is not None))
    batches = ({n: batch.column(batch.schema.get_field_index(n)).to_pylist() for n in wanted} for batch in f.iter_batches(columns=wanted, batch_size=256))
    with open(out, "x", encoding="utf-8", errors="surrogatepass") as w:
        written, dropped, budget = rows_out(batches, names, max_rows, max_bytes, max_cell, w)
    if budget is not None:
        print("budget %s" % budget)
        return STOPPED
    return 0


if __name__ == "__main__":
    sys.exit(main())
