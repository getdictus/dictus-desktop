#!/usr/bin/env bash
# Run one heavy command at a time on a shared machine: take the build lock, wait for free RAM, run the
# command, return its exit code.
#
#   scripts/heavy.sh <command> [args...]
#
#   HEAVY_LOCK_FILE    lock file                                            /tmp/dictus-gradle.lock
#   HEAVY_MIN_FREE_MB  MemAvailable needed to start, in MB (0: no check)    6144
#   HEAVY_WAIT_SECS    longest total wait, lock and RAM together            1800
#
# 6144 because a cold debug build of this app peaks at 4.7 GB, of which one C++ compiler process takes 4.5.
#
# Exit codes: the command's own; 75 when the wait ran out (command not started); 64 for a usage error;
# 73 when the lock file cannot be opened.
# Under a caller that already holds the lock (heavy.sh, `flock <lock> ...`, `flock 9` in a parent shell),
# the command runs inside that caller's lock.
# Without flock or /proc/meminfo (macOS, Windows), the command runs with a warning and no lock.
set -uo pipefail

EXIT_USAGE=64
EXIT_NO_LOCK_FILE=73
EXIT_TIMEOUT=75

say() { echo "heavy.sh: $*" >&2; }

lock_file="${HEAVY_LOCK_FILE:-/tmp/dictus-gradle.lock}"
min_free_mb="${HEAVY_MIN_FREE_MB:-6144}"
wait_secs="${HEAVY_WAIT_SECS:-1800}"
meminfo="${HEAVY_TEST_MEMINFO:-/proc/meminfo}" # for scripts/heavy_test.py only

if [ $# -eq 0 ]; then
  say "usage: scripts/heavy.sh <command> [args...]"
  exit "$EXIT_USAGE"
fi
for setting in "HEAVY_MIN_FREE_MB=$min_free_mb" "HEAVY_WAIT_SECS=$wait_secs"; do
  case "${setting#*=}" in
    '' | *[!0-9]*)
      say "$setting is not a whole number"
      exit "$EXIT_USAGE"
      ;;
  esac
done
min_free_mb=$((10#$min_free_mb))
wait_secs=$((10#$wait_secs))

if ! command -v flock > /dev/null 2>&1 || [ ! -r "$meminfo" ]; then
  say "warning: no flock or no /proc/meminfo here, running without the build lock or the RAM check"
  exec "$@"
fi

# Sets held_fds to the open descriptors through which process $1 holds the lock; fails if there are none.
# The kernel lists a flock in the fdinfo of every descriptor that shares it, so this stays exact when
# `flock 9` itself has exited.
held_fds=""
holds_lock() {
  local fd line
  held_fds=""
  for fd in "/proc/$1/fd"/*; do
    [ "$fd" -ef "$lock_file" ] || continue
    while read -r line; do
      case "$line" in lock:*FLOCK*WRITE*) held_fds="$held_fds ${fd##*/}" && break ;; esac
    done 2> /dev/null < "/proc/$1/fdinfo/${fd##*/}"
  done
  [ -n "$held_fds" ]
}

parent_of() {
  local key value
  while read -r key value; do
    [ "$key" = PPid: ] && echo "$value" && return
  done 2> /dev/null < "/proc/$1/status"
}

caller_holds_lock() {
  local pid=$$
  while [ "${pid:-0}" -gt 0 ]; do
    holds_lock "$pid" && return 0
    pid="$(parent_of "$pid")"
  done
  return 1
}

# Names and directories only: a full command line can carry a secret.
describe_holders() {
  local dir pid comm found=""
  for dir in /proc/[0-9]*; do
    pid="${dir#/proc/}"
    holds_lock "$pid" || continue
    comm="$(cat "$dir/comm" 2> /dev/null)" || continue
    found="${found:+$found, }pid $pid ($comm) in $(readlink "$dir/cwd" 2> /dev/null || echo '?')"
  done
  echo "${found:-a process this user cannot inspect, or just released}"
}

free_mb() {
  local key value _
  while read -r key value _; do
    [ "$key" = MemAvailable: ] && echo $((value / 1024)) && return
  done < "$meminfo"
  echo 0
}

helper=""
# Background plus `wait`, so that a signal ends the wait at once.
run_helper() {
  "$@" &
  helper=$!
  wait "$helper"
  local rc=$?
  helper=""
  return "$rc"
}
stop_waiting() {
  [ -z "$helper" ] || kill "$helper" 2> /dev/null
  exit "$1"
}

remaining() { echo $((deadline > SECONDS ? deadline - SECONDS : 0)); }

give_up() {
  say "gave up after ${wait_secs}s, the command was not started: $1"
  say "RAM available: $(free_mb) MB, asked: $min_free_mb MB (HEAVY_MIN_FREE_MB). Longer wait: HEAVY_WAIT_SECS."
  exit "$EXIT_TIMEOUT"
}

release_lock() { exec {lock_fd}<&-; }

take_lock() {
  [ -e "$lock_file" ] || : >> "$lock_file"
  if ! exec {lock_fd}< "$lock_file"; then
    say "cannot open the lock file $lock_file"
    exit "$EXIT_NO_LOCK_FILE"
  fi
  if ! flock -n "$lock_fd"; then
    say "waiting for $lock_file, up to $(remaining)s: held by $(describe_holders)"
    run_helper flock -w "$(remaining)" "$lock_fd" || give_up "$lock_file is held by $(describe_holders)"
  fi
}

wait_for_turn() {
  local free nap
  while :; do
    take_lock
    free="$(free_mb)"
    [ "$free" -ge "$min_free_mb" ] && return
    release_lock
    say "waiting for RAM, up to $(remaining)s, lock released: $free MB available, $min_free_mb MB asked"
    while [ "$(free_mb)" -lt "$min_free_mb" ]; do
      nap="$(remaining)"
      [ "$nap" -gt 0 ] || give_up "not enough RAM"
      run_helper sleep $((nap < 2 ? nap : 2))
    done
  done
}

deadline=$((SECONDS + wait_secs))
if ! caller_holds_lock; then
  trap 'stop_waiting 129' HUP
  trap 'stop_waiting 130' INT
  trap 'stop_waiting 143' TERM
  wait_for_turn
fi

# A terminal sends Ctrl-C to the command too; forwarding it would deliver it twice.
from_terminal() {
  local stat pgrp tpgid _
  read -r stat < "/proc/$$/stat"
  read -r _ _ pgrp _ _ tpgid _ <<< "${stat##*) }"
  [ "$pgrp" = "$tpgid" ]
}

child=""
pending=""
interrupted=0
pass_on() {
  interrupted=1
  if [ -z "$child" ]; then
    pending="$1"
  elif [ "$1" = TERM ] || [ "$1" = HUP ] || ! from_terminal; then
    kill -s "$1" "$child" 2> /dev/null
  fi
}
for signal in HUP INT QUIT TERM; do trap "pass_on $signal" "$signal"; done

(
  trap - HUP INT QUIT TERM
  # Only this script keeps the lock: a daemon the command leaves behind must not.
  holds_lock $$
  for fd in $held_fds; do exec {fd}<&-; done
  exec "$@"
) <&0 &
child=$!
[ -z "$pending" ] || kill -s "$pending" "$child" 2> /dev/null

while :; do
  interrupted=0
  wait "$child" 2> /dev/null
  rc=$?
  [ "$interrupted" = 1 ] || break
done
# Die of SIGINT when the command did: a calling script then stops too, instead of going on.
if [ "$rc" -eq 130 ]; then
  trap - INT
  kill -s INT $$
fi
exit "$rc"
