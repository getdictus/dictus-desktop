#!/usr/bin/env bash
# run.sh <tag> <deb> <signal|again|dictate>   one fresh app per plan, driven with the verify-dictus-desktop helpers.
# REPO: a dictus-desktop checkout. OUT: where results go. CORPUS_REPO: speech clips (*.wav), any will do.
set -u; T=$(cd "$(dirname "$0")" && pwd); export H=$REPO/.claude/skills/verify-dictus-desktop/helpers; tag=$1 plan=$3
bash "$T/calm.sh"
ready=$("$H/launch.sh" --deb "$2" --model parakeet-tdt-0.6b-v3 --mic "143r-$tag-$plan" 2>&1 | tail -1); [[ $ready == READY* ]] || { echo "no app: $ready"; exit 1; }
export run=$(sed 's/.*run=\([^ ]*\).*/\1/' <<< "$ready") DISPLAY=$(sed 's/.*display=\([^ ]*\).*/\1/' <<< "$ready"); export SC=$(sed -n 's/^SCRATCH=//p' "$run/run.env")
export C=$(mktemp -d /tmp/verify-dictus-corpus.XXXXXX); chmod 700 "$C"; echo "CORPUS=$C" >> "$run/run.env"; gh repo clone "$CORPUS_REPO" "$C/repo" -- --depth 1 -q > /dev/null 2>&1 || echo "clone failed"
setsid python3 -I "$T/caplink.py" "$H" "$SC" < /dev/null > /dev/null 2>&1 &
setsid env -i PATH=/usr/bin:/bin HOME="$SC/home" DISPLAY="$DISPLAY" xterm -T dictus-target -geometry 60x20+800+0 -e /usr/bin/python3 -I "$H/paste.py" counter "$SC/t.count" < /dev/null > /dev/null 2>&1 &
sleep 2; "$H/x.py" move 950 120 --abs > /dev/null; sleep 5
{ echo "$tag $plan, load $(cut -d' ' -f1 /proc/loadavg)"
  if [ "$plan" = signal ]; then python3 -I "$T/race.py" "$OUT/$tag-$plan.json" signal 10 0,5,10; else python3 -I "$T/again.py" "$OUT/$tag-$plan.json" "$plan"; fi
  echo "SIGUSR1 seen: $(cat "$SC"/home/.local/share/*/logs/*.log | grep -c 'Received SIGUSR1')"; } 2>&1 | tee "$OUT/$tag-$plan.txt"
cat "$SC"/home/.local/share/*/logs/*.log > "$OUT/$tag-$plan.log"; "$H/cleanup.sh" "$run" 2>&1 | tail -1
