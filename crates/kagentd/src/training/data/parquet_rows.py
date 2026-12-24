# The Parquet reader of KAgent (docs/specs/datasets.md section 8). Shipped with KAgent and written by it into the job's own folder; never
# taken from a dataset. Run with `python -I` inside the sandbox (no network, a memory cap, only this folder writable). It reads the mapped
# columns of one Parquet file in batches and writes one compact JSON object per row to the output file: {"i", "s", "t"?, "e"?}. A column
# that is missing or not a string column ends the run with exit 3 and one line naming it. The daemon reads the output again with its own
# bounds: what this script writes is data, never trusted.
#
# argv: input.parquet output.jsonl instruction solution [tests|-] [explanation|-]
import json
import sys

import pyarrow.parquet as pq

KEYS = ("i", "s", "t", "e")


def main():
    if len(sys.argv) != 7:
        print("the reader needs 6 arguments", file=sys.stderr)
        return 2
    source, out = sys.argv[1], sys.argv[2]
    names = [None if c == "-" else c for c in sys.argv[3:7]]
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
    wanted = [n for n in names if n is not None]
    with open(out, "x", encoding="utf-8") as w:
        for batch in f.iter_batches(columns=sorted(set(wanted)), batch_size=256):
            cols = {n: batch.column(batch.schema.get_field_index(n)).to_pylist() for n in set(wanted)}
            for r in range(batch.num_rows):
                row = {}
                for key, n in zip(KEYS, names):
                    if n is not None:
                        row[key] = cols[n][r]
                w.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")))
                w.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
