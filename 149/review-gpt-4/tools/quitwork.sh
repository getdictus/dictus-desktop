#!/usr/bin/env bash
# quitwork.sh <tag> <deb> <plan> <wpctl folder> <first> <quit_ms:unmute_delay_ms>...   one fresh app per attempt; quitwork.py does the attempt.
# REPO, OUT, CORPUS_REPO: see run.sh. The wpctl folder holds tools/wpctl-real or tools/wpctl-slow, as wpctl. The output's mute is put back at the end, whatever happens.
set -u; T=$(cd "$(dirname "$0")" && pwd); export H=$REPO/.claude/skills/verify-dictus-desktop/helpers; tag=$1 deb=$2 plan=$3 W=$4 i=$5; shift 5
w() { XDG_RUNTIME_DIR=/run/user/$(id -u) /usr/bin/wpctl "$@"; }
first_state=$(w get-volume @DEFAULT_AUDIO_SINK@); echo "output before the series: $first_state"
back() { w set-mute @DEFAULT_AUDIO_SINK@ $([[ $first_state == *MUTED* ]] && echo 1 || echo 0); echo "output after the series: $(w get-volume @DEFAULT_AUDIO_SINK@)"; }
trap back EXIT; export C=/nonexistent
while [ $# -gt 0 ]; do
  bash "$T/calm.sh"; while w status | sed -n '/^Audio/,/^Video/p' | sed -n '/Streams:/,$p' | grep -q '[0-9]\.'; do sleep 5; done
  echo "${1#*:}" > "$W/delay"
  ready=$("$H/launch.sh" --deb "$deb" --model parakeet-tdt-0.6b-v3 --mic --env "PATH=$W:/usr/bin:/bin" "143r4-$tag-$plan-$i" 2>&1 | tail -1); [[ $ready == READY* ]] || { echo "no app: $ready"; exit 1; }
  export run=$(sed 's/.*run=\([^ ]*\).*/\1/' <<< "$ready") DISPLAY=$(sed 's/.*display=\([^ ]*\).*/\1/' <<< "$ready"); export SC=$(sed -n 's/^SCRATCH=//p' "$run/run.env")
  [ -d "$C/repo" ] || { C=$(mktemp -d /tmp/verify-dictus-corpus.XXXXXX); chmod 700 "$C"; gh repo clone "$CORPUS_REPO" "$C/repo" -- --depth 1 -q > /dev/null 2>&1 || echo "clone failed"; }
  [ $# -eq 1 ] && echo "CORPUS=$C" >> "$run/run.env"
  setsid bash -c 'while [ -d "$3" ]; do python3 -I "$1" "$2" "$3"; sleep .2; done' _ "$T/caplink.py" "$H" "$SC" < /dev/null > /dev/null 2>&1 &
  setsid env -i PATH=/usr/bin:/bin HOME="$SC/home" DISPLAY="$DISPLAY" xterm -T dictus-target -geometry 60x20+800+0 -e /usr/bin/python3 -I "$H/paste.py" counter "$SC/t.count" < /dev/null > /dev/null 2>&1 &
  "$H/x.py" click 628 238 > /dev/null; sleep 1; "$H/x.py" move 950 120 --abs > /dev/null; sleep 2
  timeout 90 python3 -I "$T/quitwork.py" "$OUT/$tag-$plan-$i.json" "${1%%:*}" 2>&1 | tail -3 | sed "s/^{/{'unmute_delay_ms': ${1#*:}, /" | tee -a "$OUT/$tag-$plan.txt"
  "$H/cleanup.sh" "$run" 2>&1 | tail -1 | grep -v "^CLEANUP OK"; i=$((i + 1)); shift
done
