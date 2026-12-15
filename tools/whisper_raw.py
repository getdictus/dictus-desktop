"""Rebuild each whisper_full run's best-decoder text from whisper.cpp's stderr trace."""
import re, sys
beam = re.compile(r"beam search: decoder (\d+): from decoder (\d+):")
tok = re.compile(r"whisper_full_with_state: id = +(\d+), decoder = (\d+), token = +\d+, .*?result_len = +\d+ '(.*)'$")
best = re.compile(r"best decoder = (\d+)")
start = re.compile(r"decoding with (\d+) decoders")
seqs, mapping, step, runs = None, {}, None, []
for raw in open(sys.argv[1], "rb"):
    line = raw.rstrip(b"\n").decode("latin-1")
    if m := start.search(line):
        n = int(m.group(1)); seqs = [[] for _ in range(n)]; mapping = {}; step = None; continue
    if seqs is None: continue
    if m := beam.search(line):
        mapping[int(m.group(1))] = int(m.group(2)); continue
    if m := tok.search(line):
        i, d, text = int(m.group(1)), int(m.group(2)), m.group(3)
        if i != step:
            if mapping:
                old = [list(s) for s in seqs]
                for dst, src in mapping.items(): seqs[dst] = list(old[src])
                mapping = {}
            step = i
        seqs[d].append(text); continue
    if m := best.search(line):
        out = "".join(t for t in seqs[int(m.group(1))] if not t.startswith("[_")).encode("latin-1").decode("utf-8", "replace")
        runs.append(out.strip()); seqs = None
for k, r in enumerate(runs, 1): print(f"run {k}: {r!r}")
