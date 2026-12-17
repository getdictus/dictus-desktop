#!/usr/bin/env bash
# Feature `models.long-audio` on tier 1: ONE dictation made of several corpus clips played back to back
# into the run's virtual microphone, so it can run past 2 minutes. Start and stop go through
# `dictus --toggle-transcription` (cli.sh); the text is read from the isolated history.db.
#   journey-long-dictation.sh <model-id> <clip-id> <clip-id>...
# The model must already be the selected one (seeded with launch.sh --model, or picked in the UI).
# Verdict (dictation.py score-long): the recording is as long as the clips, the transcript has at least
# 80 % of the reference's word count, and 80 % of the reference's last 15 words are among the
# transcript's last 30 (`tail`): a transcript cut part way through fails on tail.
# Last line: JOURNEY long-dictation PASS|FAIL wer=… tail=… coverage=… … dur_s=… model=…
# Corpus rules: internal testing only. Texts and transcripts never reach stdout, the run dir or a capture.
# launch-args: --mic
set -uo pipefail
source "$(dirname "$0")/env.sh"
model="${1:?usage: journey-long-dictation.sh <model-id> <clip-id>...}"
shift
[ $# -gt 0 ] || { echo "error: give at least one clip id" >&2; exit 1; }
# The tail check needs a last clip whose words appear nowhere else: a repeated clip would let a
# transcript that stops one copy early still match the last 15 words.
[ "$(printf '%s\n' "$@" | sort | uniq -d)" = "" ] || { echo "error: each clip id may appear only once" >&2; exit 1; }
run="$(resolve_run "")" || die "no run of this session"
export DICTUS_VERIFY_RUN="$run" DISPLAY="$(ledger_get "$run" DISPLAY)"
H="$DICTUS_HELPERS"
scratch="$(ledger_get "$run" SCRATCH)"
data="$(run_data "$run")"
db="$data/history.db"
fail() { report "$run" "JOURNEY long-dictation FAIL: $1"; echo "JOURNEY long-dictation FAIL: $1"; exit 1; }
setting() { python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1]))["settings"].get(sys.argv[2],""))' "$data/settings_store.json" "$1" 2>/dev/null; }
py() { python3 -I "$H/$1" "${@:2}"; }

[ "$(ledger_get "$run" MIC)" = 1 ] || fail "precondition: launch.sh --mic (no virtual microphone)"
[ "$(setting selected_model)" = "$model" ] || fail "precondition: $model is not the selected model"

corpus="$(mktemp -d /tmp/verify-dictus-corpus.XXXXXX)" || fail "mktemp"
chmod 700 "$corpus"
ledger_set "$run" CORPUS "$corpus"
gh repo clone "$DICTUS_CORPUS_REPO" "$corpus/repo" -- --depth 1 -q > /dev/null 2>&1 || fail "gh repo clone $DICTUS_CORPUS_REPO"
report "$run" "CORPUS $DICTUS_CORPUS_REPO@$(git -C "$corpus/repo" rev-parse --short HEAD) in $corpus (mode 700)"
dur="$(py dictation.py concat "$corpus/repo" "$corpus/long.wav" "$@")" || fail "concat"
report "$run" "LONG CLIP $* = ${dur}s"

m="$("$H/log.sh" mark)"
before="$(py dictation.py last-id "$db")"
"$H/cli.sh" --toggle-transcription > /dev/null || fail "cli start"
"$H/log.sh" wait 'TranscribeAction::start called' 10 "$m" > /dev/null || fail "the app did not start recording"
py mic.py "$scratch" link 15 > /dev/null || fail "virtual mic link"
"$H/log.sh" wait "Successfully loaded transcription model: $model" 180 0 > /dev/null || fail "model $model did not load"
py mic.py "$scratch" play "$corpus/long.wav" > /dev/null || fail "play"
t_stop="$(date +%s%N)"
"$H/cli.sh" --toggle-transcription > /dev/null || fail "cli stop"
row="$(py dictation.py wait-row "$db" "$before" "$t_stop" 600)" || fail "no history entry after stop"
row_id="$(sed -n 's/^row=\([0-9]*\) .*/\1/p' <<< "$row")"
score="$(py dictation.py score-long "$corpus/repo" "$db" "$row_id" "$@")" || fail "score"
tr_ms="$(py dictation.py transcribe-ms "$data/logs" "$m")"
leak="$(py dictation.py leak-check "$corpus/repo" "$db" "$run")" || { report "$run" "$leak"; fail "$leak"; }
report "$run" "$leak"
line="JOURNEY long-dictation $score ${row#row=* } transcribe_ms=$tr_ms dur_s=$dur clips=$(IFS=,; echo "$*") model=$model"
report "$run" "$line"
echo "$line"
[ "${score%% *}" = PASS ]
