#!/usr/bin/env bash
# Proof image of one recorded pair: each track's whole waveform and its first 40 s, labelled with
# the levels from analysis.json (run `system-audio-spike analyze` first).
#   proof.sh <out-dir> <title> <png>
set -euo pipefail
out="$1" title="$2" png="$3"
tmp="$(mktemp -d)"
label() {
  python3 -I -c "import json,sys; a=json.load(open(sys.argv[1]))[sys.argv[2]]; print(f\"{sys.argv[2]}.wav   {a['seconds']:.1f} s   RMS {a['rms_dbfs']:.1f} dBFS   peak {a['peak_dbfs']:.1f} dBFS\")" \
    "$out/analysis.json" "$1"
}
for f in me others; do
  printf '%s' "$(label $f)" > "$tmp/$f.txt"
  ffmpeg -loglevel error -y -i "$out/$f.wav" -filter_complex \
    "[0:a]showwavespic=s=1200x200:colors=0x60a5fa:scale=lin,format=rgba[w];color=c=0x111827:s=1200x200[bg];[bg][w]overlay=format=auto,drawtext=textfile='$tmp/$f.txt':x=12:y=10:fontcolor=white:fontsize=20" \
    -frames:v 1 "$tmp/$f-all.png"
  ffmpeg -loglevel error -y -t 40 -i "$out/$f.wav" -filter_complex \
    "[0:a]showwavespic=s=600x200:colors=0x34d399:scale=lin,format=rgba[w];color=c=0x111827:s=600x200[bg];[bg][w]overlay=format=auto,drawtext=text='first 40 s':x=12:y=10:fontcolor=white:fontsize=20" \
    -frames:v 1 "$tmp/$f-zoom.png"
  ffmpeg -loglevel error -y -i "$tmp/$f-all.png" -i "$tmp/$f-zoom.png" -filter_complex hstack "$tmp/$f.png"
done
printf '%s' "$title" > "$tmp/title.txt"
ffmpeg -loglevel error -y -f lavfi -i color=c=0x030712:s=1800x48 -filter_complex \
  "drawtext=textfile='$tmp/title.txt':x=12:y=12:fontcolor=white:fontsize=24" -frames:v 1 "$tmp/title.png"
ffmpeg -loglevel error -y -i "$tmp/title.png" -i "$tmp/me.png" -i "$tmp/others.png" \
  -filter_complex "[0][1][2]vstack=inputs=3" "$png"
rm -r "$tmp"
echo "PROOF $png"
