#!/usr/bin/env bash
# quit.sh <tag> <deb> <cancel|recording> <first> <last>   one fresh app per attempt; quit.py does the attempt.
# REPO, OUT: see run.sh. REAL: a folder whose wpctl is tools/wpctl-real. The output's mute is put back at the end, whatever happens.
set -u; T=$(cd "$(dirname "$0")" && pwd); export H=$REPO/.claude/skills/verify-dictus-desktop/helpers; tag=$1 what=$3
w() { XDG_RUNTIME_DIR=/run/user/$(id -u) /usr/bin/wpctl "$@"; }
first_state=$(w get-volume @DEFAULT_AUDIO_SINK@); echo "output before the series: $first_state"
back() { w set-mute @DEFAULT_AUDIO_SINK@ $([[ $first_state == *MUTED* ]] && echo 1 || echo 0); echo "output after the series: $(w get-volume @DEFAULT_AUDIO_SINK@)"; }
trap back EXIT
for i in $(seq "$4" "$5"); do
  bash "$T/calm.sh"; while w status | sed -n '/^Audio/,/^Video/p' | sed -n '/Streams:/,$p' | grep -q '[0-9]\.'; do sleep 5; done
  ready=$("$H/launch.sh" --deb "$2" --model parakeet-tdt-0.6b-v3 --mic --env "PATH=$REAL:/usr/bin:/bin" "143r3-$tag-$what-$i" 2>&1 | tail -1); [[ $ready == READY* ]] || { echo "no app: $ready"; continue; }
  export run=$(sed 's/.*run=\([^ ]*\).*/\1/' <<< "$ready") DISPLAY=$(sed 's/.*display=\([^ ]*\).*/\1/' <<< "$ready"); export SC=$(sed -n 's/^SCRATCH=//p' "$run/run.env") C=/nonexistent
  setsid bash -c 'while [ -d "$3" ]; do python3 -I "$1" "$2" "$3"; sleep .2; done' _ "$T/caplink.py" "$H" "$SC" < /dev/null > /dev/null 2>&1 &
  "$H/x.py" click 628 238 > /dev/null; sleep 1
  timeout 60 python3 -I "$T/quit.py" "$OUT/$tag-quit-$what-$i.json" "$what" 1 2>&1 | tail -3 | tee -a "$OUT/$tag-quit-$what.txt"
  "$H/cleanup.sh" "$run" 2>&1 | tail -1 | grep -v "^CLEANUP OK"
done
