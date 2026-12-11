#!/usr/bin/env bash
# macOS bench: plays a 3 kHz marker (0.1 s every 30 s, silence in between, nothing else) on the
# default output at low volume, records both tracks and measures drift from the markers. The
# loopback track gets each marker digitally; the microphone hears it from the speakers.
#
#   macos.sh <bin> <secs> <out-dir> [afplay volume 0..1, default 0.3]
#
# The first run asks for Microphone and System Audio Recording, for the app that launched this
# script (Terminal, or the app hosting the shell). Recording starts once both are answered;
# the recorder's log is <out-dir>/record.log.
set -euo pipefail
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")" secs="$2" out="$3" vol="${4:-0.3}"
mkdir -p "$out"
# 5 s of silence first, so the first marker lands after recording has started.
python3 -I - "$((secs + 5))" "$out/feed.wav" <<'PY'
import math, struct, sys, wave
secs, path, rate, period = int(sys.argv[1]), sys.argv[2], 16000, 30
beep = b"".join(struct.pack("<h", int(16383 * math.sin(2 * math.pi * 3000 * i / rate))) for i in range(rate // 10))
cycle = beep + b"\0\0" * (period * rate - rate // 10)
with wave.open(path, "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate)
    w.writeframes(b"\0\0" * 5 * rate + cycle * (secs // period + 1))
PY
# Opening the streams waits for the permission prompts, so play only once both are open.
"$bin" record --seconds "$secs" --out "$out" 2> "$out/record.log" &
recorder=$!
until grep -q '^others: ' "$out/record.log"; do
  kill -0 "$recorder" 2> /dev/null || { cat "$out/record.log"; exit 1; }
  sleep 1
done
afplay -v "$vol" -t "$secs" "$out/feed.wav" &
player=$!
wait "$recorder"
wait "$player"
"$bin" analyze --dir "$out" > /dev/null
python3 -I -c 'import json, sys; a = json.load(open(sys.argv[1])); print(json.dumps({k: {x: a[k][x] for x in ("rms_dbfs", "peak_dbfs")} for k in ("me", "others")} | {"markers": a["markers"]["drift"]}, indent=2))' "$out/analysis.json"
