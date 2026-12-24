#!/usr/bin/env bash
# smart-run.sh <tag> <out> <end|again> [delay ms]   one Smart Mode dictation in the app started by smart-setup.sh
#   end    nothing follows: the outro, then the fade
#   again  a new dictation is started <delay> ms after the end of the first; then one click on the X
set -u; . /tmp/dictus-140c/smart.env
H=/home/pierre/Dev/dictus-desktop-140-main/.claude/skills/verify-dictus-desktop/helpers; T=$(dirname "$0"); out=$2; name=$1-smart-$3
logd=$(dirname "$(find "$SC/home" -name settings_store.json)")/logs; pid=$(sed -n 's/^APP_DICTUS=\([0-9]*\).*/\1/p' "$run/run.env")
"$H/x.py" move 700 850 --abs > /dev/null
M=$("$H/log.sh" mark); "$H/cli.sh" --toggle-post-process > /dev/null; sleep 0.8; python3 -I "$H/mic.py" "$SC" link 15 > /dev/null || echo "mic link failed"
"$H/log.sh" wait 'Recording started in' 20 "$M" > /dev/null; sleep 1
python3 -I "$H/mic.py" "$SC" play "$C/repo/elevenlabs/en/en-02-reminder.wav" > /dev/null
python3 -I "$T/again.py" "$pid" "$logd" "${4:--1}" > "$out/$name.times" & a=$!
nice -n 19 ffmpeg -hide_banner -nostats -y -f x11grab -framerate 30 -video_size 420x104 -i "$DISPLAY.0+0,22" -t 9 -c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p "$out/$name.mp4" < /dev/null 2> "$out/$name.ffmpeg" & r=$!
sleep 1; "$H/cli.sh" --toggle-post-process > /dev/null; wait $a
if [ "$3" = again ]; then
  "$H/log.sh" wait 'overlay shown' 10 "$("$H/log.sh" mark)" > /dev/null & python3 -I "$H/mic.py" "$SC" link 15 > /dev/null || echo "mic link failed"
  sleep 1.5; echo "click_ms=$(date +%s%3N)" >> "$out/$name.times"; "$H/x.py" click 350 74 --abs > /dev/null; sleep 1.2
  echo "cancellations logged after the click: $("$H/log.sh" since "$M" | grep -c 'Initiating operation cancellation')"
fi
wait $r; echo "video_ms=$(sed -n 's/.*start: \([0-9]*\)\.\([0-9]\{3\}\).*/\1\2/p' "$out/$name.ffmpeg" | head -1)" >> "$out/$name.times"; echo "== $name"; cat "$out/$name.times"
"$H/log.sh" since "$M" | grep -E "Initiating operation|Recording started in|Start feedback|stop called|Transcription completed in|Sending chat|pasted succ|End feedback|discarding|Failed" | cut -c1-190
[ "$3" = again ] && { "$H/cli.sh" --cancel > /dev/null; sleep 2; }
true
