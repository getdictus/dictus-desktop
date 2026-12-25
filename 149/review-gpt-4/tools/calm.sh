#!/usr/bin/env bash
# calm.sh   returns only when 4096 MB are available and the load is under 5; no time limit
while :; do read -r l _ < /proc/loadavg; [ "$(free -m | awk 'NR==2{print $7}')" -ge 4096 ] && [ "${l%.*}" -lt 5 ] && exit 0; sleep 15; done
