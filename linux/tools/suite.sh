#!/usr/bin/env bash
# suite.sh <before|after> <deb> <wayland|hover|x11> <out-dir>   one tier 1 run of the #140 proof, then Cleanup
#   wayland  nested GNOME (transparency visible), Parakeet V3: text inserted, X, second click after the fade
#   hover    nested GNOME, Parakeet V3: the mouse over the circle while transcribing (also part of wayland)
#   x11      plain Xvfb (transparent parts are black), Parakeet V3: text into an xterm, the real Escape key
set -u
avail=$(free -m | awk "NR==2{print \$7}"); [ "$avail" -ge 4000 ] || { echo "only $avail MB available: not launched"; exit 3; }
tag=$1 deb=$2 phase=$3 out=$4
H=/home/pierre/Dev/dictus-desktop-140-main/.claude/skills/verify-dictus-desktop/helpers
mkdir -p "$out"
trap '"$H/cleanup.sh" 2>&1 | tail -1' EXIT
model=parakeet-tdt-0.6b-v3; 
wm=(--wm gnome-wayland); [ "$phase" = x11 ] && wm=()
ready=$("$H/launch.sh" --deb "$deb" --model $model --mic "${wm[@]}" "pr140-$tag-$phase" 2>&1 | tail -1)
echo "$ready"; [[ $ready == READY* ]] || exit 1
run=$(sed 's/.*run=\([^ ]*\).*/\1/' <<< "$ready"); export DISPLAY=$(sed 's/.*display=\([^ ]*\).*/\1/' <<< "$ready")
SC=$(sed -n 's/^SCRATCH=//p' "$run/run.env")
x() { "$H/x.py" "$@" > /dev/null; }
grab() { ffmpeg -loglevel error -y -f x11grab -draw_mouse 0 -video_size "$2" -i "$DISPLAY.0+$3" -frames:v 1 "$1"; }
rec() { nice -n 19 ffmpeg -loglevel error -y -f x11grab -framerate 30 -video_size $size -i "$DISPLAY.0+$off" -t "$2" -c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p "$1" < /dev/null & recpid=$!; }
logs() { "$H/log.sh" since "$1" | grep -E "Initiating operation|Recording started in|TranscribeAction::stop called|Transcription completed in|Using paste|pasted succ|Failed to paste|discarding|Starting async" | cut -c1-150; }
# Overlay Position = Bottom
if [ "$phase" = x11 ]; then
  "$H/nav.sh" advanced > /dev/null; x click 534 195; sleep 1; x click 468 254; sleep 1; park="900 450"
else
  x click 384 353 --abs; sleep 1.5; x click 833 357 --abs; sleep 1; x click 767 415 --abs; sleep 1; park="700 850"
fi
data=$(find "$SC/home" -name settings_store.json | head -1)
grep -o '"overlay_position": *"[a-z]*"' "$data"
C=$(mktemp -d /tmp/verify-dictus-corpus.XXXXXX); chmod 700 "$C"; echo "CORPUS=$C" >> "$run/run.env"
gh repo clone getdictus/dictus-test-voices "$C/repo" -- --depth 1 -q > /dev/null 2>&1 || echo "clone failed"
wav="$C/repo/elevenlabs/en/en-02-reminder.wav"
if [ "$phase" = x11 ]; then
  setsid env -i PATH=/usr/bin:/bin HOME="$SC/home" DISPLAY="$DISPLAY" xterm -T dictus-target -geometry 90x24+690+0 -e /usr/bin/python3 -I "$H/paste.py" counter "$SC/t.count" < /dev/null > /dev/null 2>&1 &
  sleep 1.5; park="900 150"
fi
start() { # start a recording with a live microphone
  x move $park --abs; M=$("$H/log.sh" mark); "$H/cli.sh" --toggle-transcription > /dev/null; sleep 0.8
  python3 -I "$H/mic.py" "$SC" link 15 > /dev/null || echo "mic link failed"
  "$H/log.sh" wait 'Recording started in' 20 "$M" > /dev/null || echo "no recording"; sleep 1; }
size=420x104 off=0,22 cx=350 cy=74
if [ "$phase" = x11 ]; then
  start; geo=$(xwininfo -root -tree | sed -n 's/.*"Recording".* \([0-9]*x[0-9]*\)+[-0-9]*+[-0-9]* *+\([-0-9]*\)+\([-0-9]*\)$/\1 \2 \3/p' | head -1); echo "overlay window: $geo"
  read -r _ ox oy <<< "$geo"; size=400x124 off=$ox,$oy cx=$((ox + 349)) cy=$((oy + 42)); grab "$out/$tag-x11-screen-recording.png" $size $off
  "$H/cli.sh" --cancel > /dev/null; sleep 2
fi
"$H/log.sh" wait "Successfully loaded transcription model" 1 0 > /dev/null || { start; "$H/log.sh" wait "Successfully loaded transcription model" 180 0 > /dev/null; "$H/cli.sh" --cancel > /dev/null; sleep 2; }

text() { start; python3 -I "$H/mic.py" "$SC" play "$wav" > /dev/null; rec "$out/$tag-$phase-text.mp4" 6; sleep 1.2; "$H/cli.sh" --toggle-transcription > /dev/null; wait $recpid; echo "== text"; logs "$M"; sleep 1; }
hover() { # the mouse is on the circle before the stop and stays there while transcribing
  start; python3 -I "$H/mic.py" "$SC" play "$wav" > /dev/null; x move $((cx - 8)) $((cy - 8)) --abs; sleep 0.2; x move $cx $cy --abs; sleep 0.5
  rec "$out/$tag-hover-transcribing.mp4" 5; sleep 1.2; "$H/cli.sh" --toggle-transcription > /dev/null; wait $recpid; echo "== hover while transcribing"; logs "$M"; sleep 1; }
[ "$phase" = x11 ] || hover
case $phase in
wayland) text
  start; rec "$out/$tag-x.mp4" 4; sleep 1.2; x click $cx $cy --abs; wait $recpid; echo "== one click on X"; logs "$M"; sleep 1
  start; rec "$out/$tag-second-click.mp4" 4; sleep 1.2; x click $cx $cy --abs; sleep 0.5; x click $cx $cy --abs; wait $recpid; echo "== second click 0.5 s after the first"; logs "$M" ;;
x11) text; echo "xterm: $(cat "$SC/t.count" | cut -d' ' -f1)"
  start; rec "$out/$tag-x11-escape.mp4" 4; sleep 1.2; x key Escape; wait $recpid; echo "== Escape key"; logs "$M"; echo "xterm: $(cat "$SC/t.count" | cut -d' ' -f1)" ;;
hover) ;;
esac
