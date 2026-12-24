#!/bin/zsh
# case.sh <app-binary> <pid> <outdir> <normal|cancel|hover>   (recording toggled with SIGUSR2, cancel with --cancel)
D=${0:A:h}; BIN=$1; PID=$2; OUT=$3; CASE=$4
mkdir -p $OUT; : > $OUT/events.txt
ev() { echo "$($D/warp | cut -d' ' -f1) $1" >> $OUT/events.txt }
case $CASE in normal) SECS=9;; cancel) SECS=6;; hover) SECS=8;; esac
$D/rec $PID $SECS $OUT > $OUT/rec.txt 2>&1 &
R=$!
for i in {1..50}; do grep -q READY $OUT/rec.txt && break; sleep 0.1; done
ev start; kill -USR2 $PID; sleep 1
case $CASE in
 normal) say -v Samantha "This is a test of the overlay."; ev stop; kill -USR2 $PID;;
 cancel) sleep 1; ev cancel; $BIN --cancel >/dev/null 2>&1;;
 hover)
  read X Y <<< $(sed -nE 's/^window [0-9]+ Recording \(([-0-9.]+), ([-0-9.]+),.*/\1 \2/p' $OUT/rec.txt | head -1)
  OLD=($($D/warp)); ev hover_on; $D/glide $((X+350)) $((Y-60)) $((X+350)) $((Y+42)); $D/glide $((X+340)) $((Y+42)) $((X+355)) $((Y+42)); sleep 1
  ev hover_off; $D/warp $OLD[2] $OLD[3] >/dev/null; sleep 1; ev cancel; $BIN --cancel >/dev/null 2>&1;;
esac
wait $R; cat $OUT/rec.txt $OUT/events.txt
