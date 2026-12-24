#!/usr/bin/env bash
# smart-setup.sh <tag> <deb>   launch in the nested GNOME, Overlay Position Bottom; leaves the app running
set -u
avail=$(free -m | awk "NR==2{print \$7}"); [ "$avail" -ge 4000 ] || { echo "only $avail MB available: not launched"; exit 3; }
H=/home/pierre/Dev/dictus-desktop-140-main/.claude/skills/verify-dictus-desktop/helpers
ready=$("$H/launch.sh" --deb "$2" --model parakeet-tdt-0.6b-v3 --mic --wm gnome-wayland "pr140c-$1-smart" 2>&1 | tail -1)
echo "$ready"; [[ $ready == READY* ]] || exit 1
run=$(sed 's/.*run=\([^ ]*\).*/\1/' <<< "$ready"); export DISPLAY=$(sed 's/.*display=\([^ ]*\).*/\1/' <<< "$ready")
SC=$(sed -n 's/^SCRATCH=//p' "$run/run.env")
"$H/x.py" click 384 353 --abs > /dev/null; sleep 1.5; "$H/x.py" click 833 357 --abs > /dev/null; sleep 1; "$H/x.py" click 767 415 --abs > /dev/null; sleep 1
C=$(mktemp -d /tmp/verify-dictus-corpus.XXXXXX); chmod 700 "$C"; echo "CORPUS=$C" >> "$run/run.env"
gh repo clone getdictus/dictus-test-voices "$C/repo" -- --depth 1 -q > /dev/null 2>&1 || echo "clone failed"
printf 'run=%q SC=%q C=%q\nexport DISPLAY=%q\n' "$run" "$SC" "$C" "$DISPLAY" > /tmp/dictus-140c/smart.env
# Smart Mode through the stub (stub.py): Post Process page, model name typed in the "Custom (local)" provider
x() { "$H/x.py" "$@" > /dev/null; }
x click 385 481 --abs; sleep 2; x click 600 271 --abs; x key Page_Down; sleep 1; x click 971 640 --abs; sleep 1.5
x click 640 330 --abs; sleep 1; x type stub-model; sleep 0.7; x key Return; sleep 1.5; x click 370 267 --abs
grep -o '"custom": *"[a-z-]*"\|"overlay_position": *"[a-z]*"' "$(find "$SC/home" -name settings_store.json)"
# load the speech model once, with the microphone linked (without a source, opening the stream blocks)
"$H/cli.sh" --toggle-transcription > /dev/null; sleep 0.8; python3 -I "$H/mic.py" "$SC" link 15 | tail -1
"$H/log.sh" wait "Successfully loaded transcription model" 60 0 > /dev/null || echo "model not loaded"; sleep 1; "$H/cli.sh" --cancel; sleep 2
