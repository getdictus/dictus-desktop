#!/usr/bin/env bash
# Tier 2: the Windows VM dictus-win (libvirt, 4 GB) on this Linux host. Never the domain `windows`.
#   vm.sh start [snapshot]   new tier-2 run, run lock + watchdog, revert to <snapshot> (default
#                            clean-no-vcredist), start, wait for guest-ping (max 10 min). Ends: VM READY
#   vm.sh fetch <pr> <run-id>
#                            download the Windows x64 installer of <pr> built by that pr-test-build.yml
#                            run into the run's scratch dir. Never tries another run: fails if the
#                            Windows x64 job of this one did not succeed or left no such artifact.
#                            Any fetch, even refused, drops the previous installer and stops our HTTP
#                            server: run serve again. Ends: INSTALLER <file>
#   vm.sh fetch-release <release-id> [nsis|msi]
#                            download the Windows x64 installer (default NSIS) of a release, drafts
#                            included, by asset id through the API into the same dir. Ends: INSTALLER <file>
#   vm.sh serve              serve that dir over HTTP on 192.168.122.1 only, in place of our previous
#                            server. Ends: SERVING <url>
#   vm.sh install            download in the guest, compare its sha256 with INSTALLER, stop a running
#                            Dictus, then install. NSIS: silent per-user install as user dictus
#                            (scheduled task), wait for the task to finish with result 0. MSI:
#                            per-machine msiexec /qn as SYSTEM.
#                            Ends: INSTALLED <dictus.exe>
#   vm.sh launch             as user dictus: start Dictus, wait 30 s, list its process. Ends: RUNNING pid=…
#                            or an error with the launch task's state and result
#   vm.sh app '<args>'       as user dictus: run the installed dictus.exe with <args> (e.g.
#                            --toggle-transcription, handed to the running instance). Ends: APP <args>
#   vm.sh ps '<powershell>'  run PowerShell in the guest as SYSTEM (vm-exec.py)
# fetch, fetch-release, serve and install of one session never overlap: one started while another runs
# is refused (lock vm-cmd.lock in the run dir).
# Screenshot: shot.sh <name> (virsh screenshot of the whole VM screen). Teardown: cleanup.sh
# (destroy + revert to clean-no-vcredist, stop the HTTP server, delete the installers, release the run lock).
# The VM takes the same run lock as tier 1 (DICTUS_RUN_LOCK), never the shared build lock.
set -euo pipefail
source "$(dirname "$0")/env.sh"
[ "$DICTUS_VM" = dictus-win ] || die "this skill drives dictus-win only"
PORT="${DICTUS_HTTP_PORT:-8765}"
TASK_USER="dictus"
NSIS_EXE='C:\Users\dictus\AppData\Local\Dictus\dictus.exe'
MSI_EXE='C:\Program Files\Dictus\dictus.exe'
REPO="getdictus/dictus-desktop"
cmd="${1:?usage: vm.sh start|fetch|fetch-release|serve|install|launch|app|ps}"; shift
gexec() { "$DICTUS_HELPERS/vm-exec.py" "$DICTUS_VM" "$@"; }

# Run a command line in the guest as user dictus on its desktop: a guest-agent process runs as
# SYSTEM, has no desktop, and a silent per-user NSIS install as SYSTEM lands in the system profile.
as_user() {
  local name="$1" exe="$2" args="${3:+ -Argument '$3'}"
  # Stop: after a failed Register, Start would run the previous task of that name.
  gexec "\$ErrorActionPreference = 'Stop';
\$a = New-ScheduledTaskAction -Execute '$exe'$args;
\$p = New-ScheduledTaskPrincipal -UserId '$TASK_USER' -LogonType Interactive;
Register-ScheduledTask -TaskName '$name' -Action \$a -Principal \$p -Force | Out-Null;
Start-ScheduledTask -TaskName '$name'; 'started $name'" 60
}

# "<State> 0x<LastTaskResult>" of a scheduled task. 0x00041303: has not run yet; 0x00041301: running.
task_state() {
  gexec "\$t = Get-ScheduledTask -TaskName '$1'; '{0} 0x{1:X8}' -f \$t.State, (\$t | Get-ScheduledTaskInfo).LastTaskResult" 60 |
    tr -d '\r' | grep -E '^[A-Za-z]+ 0x[0-9A-F]{8}' | tail -1 || true
}

# One fetch, fetch-release, serve or install at a time per session, so that none changes the installer
# under another. No wait by default: a waiting command could resume after cleanup.sh. Held on fd 9
# until the command ends, by its child processes too. Neither the run lock nor the build lock.
lock_session() {
  exec 9> "$1/vm-cmd.lock"
  flock -w "${DICTUS_CMD_LOCK_WAIT_S:-0}" 9 || die "another vm.sh command of this session is still running: wait for it to end, then retry"
}

# Stop the HTTP server of this run, and only it: checked by pid and start time.
stop_server() {
  local ref; ref="$(ledger_get "$1" HTTP)"
  [ -n "$ref" ] || return 0
  if ref_alive "$ref"; then kill -TERM "${ref%%:*}" || true; fi
  for _ in $(seq 20); do ref_alive "$ref" || break; sleep 0.25; done
  if ref_alive "$ref"; then die "our HTTP server (pid ${ref%%:*}) does not stop"; fi
  ledger_set "$1" HTTP ""
}

# Every fetch starts here: no installer, no server left from the previous one, even if it is refused.
forget_installer() {
  ledger_set "$1" INSTALLER ""
  stop_server "$1"
}

# A new empty dir per fetch, under the scratch dir that cleanup.sh deletes.
new_installer_dir() {
  local scratch; scratch="$(ledger_get "$1" SCRATCH)"
  [ -n "$scratch" ] && [ -d "$scratch" ] || die "no scratch dir in $1/run.env"
  mkdir -p "$scratch/installers"
  mktemp -d "$scratch/installers/XXXXXX"
}

case "$cmd" in
  start)
    snap="${1:-$DICTUS_VM_CLEAN_SNAPSHOT}"
    "${VIRSH[@]}" domstate "$DICTUS_VM" | grep -q 'shut off' || die "$DICTUS_VM is not shut off: someone else is using it"
    run="$(run_begin tier2 "vm-$snap" | tail -1)"
    trap 'rc=$?; [ $rc -eq 0 ] || { echo "VM START FAILED: cleaning up" >&2; bash "$DICTUS_HELPERS/cleanup.sh" "$run" >&2 || true; }' EXIT
    run_hold "$run"
    ledger_set "$run" VM_STARTED 1
    ledger_set "$run" SCRATCH "$(mktemp -d /tmp/verify-dictus-desktop.XXXXXX)"
    "${VIRSH[@]}" snapshot-revert "$DICTUS_VM" "$snap" > /dev/null
    "${VIRSH[@]}" domstate "$DICTUS_VM" | grep -q running || "${VIRSH[@]}" start "$DICTUS_VM" > /dev/null
    t0="$(date +%s)"
    until "${VIRSH[@]}" qemu-agent-command "$DICTUS_VM" '{"execute":"guest-ping"}' > /dev/null 2>&1; do
      [ $(($(date +%s) - t0)) -lt 600 ] || die "no guest-ping after 10 min"
      sleep 10
    done
    report "$run" "VM READY snapshot=$snap after $(($(date +%s) - t0))s"
    echo "VM READY run=$run snapshot=$snap boot=$(($(date +%s) - t0))s"
    ;;
  fetch)
    run="$(resolve_run)" || die "no run: vm.sh start first"
    lock_session "$run"
    forget_installer "$run"
    pr="${1:?usage: vm.sh fetch <pr> <run-id>}"
    id="${2:-}"
    [[ "$id" =~ ^[0-9]+$ ]] || die "usage: vm.sh fetch <pr> <run-id>. The run id is the number at the end of the link in the 'Test Build Ready' comment on PR #$pr, or in the /actions/runs/<id> URL of the PR Test Build run in the Actions tab"
    name="handy-pr-$pr-x86_64-pc-windows-msvc"
    workflow="$(gh api "repos/$REPO/actions/runs/$id" --jq .path)" || die "workflow run $id not readable"
    [ "$workflow" = ".github/workflows/pr-test-build.yml" ] || die "workflow run $id is not a pr-test-build.yml run: $workflow"
    # The Windows x64 job, not the whole run: another platform or the PR comment may have failed.
    job="$(gh api "repos/$REPO/actions/runs/$id/jobs?per_page=100" --paginate \
      --jq '.jobs[] | select(.name == "build-test (windows-latest, x86_64-pc-windows-msvc) / build") | "\(.status) \(.conclusion)"')" ||
      die "jobs of workflow run $id not readable"
    [ "$job" = "completed success" ] || die "workflow run $id has no successful Windows x64 job: ${job:-no such job}. Nothing downloaded"
    found="$(gh api "repos/$REPO/actions/runs/$id/artifacts?name=$name" --jq '[.artifacts[] | select(.expired | not)] | length')" ||
      die "artifacts of workflow run $id not readable"
    [ "$found" -gt 0 ] || die "workflow run $id has no artifact $name (other PR, or expired). Nothing downloaded"
    dir="$(new_installer_dir "$run")"
    gh run download "$id" -R "$REPO" -n "$name" -D "$dir"
    exe="$(find "$dir" -name '*-setup.exe' | head -1)"
    [ -n "$exe" ] || die "no *-setup.exe in $name"
    ledger_set "$run" INSTALLER "$exe"
    report "$run" "FETCHED run=$id artifact=$name file=$(basename "$exe") sha=$(sha256sum "$exe" | cut -c1-16)"
    echo "INSTALLER $exe (workflow run $id)"
    ;;
  fetch-release)
    run="$(resolve_run)" || die "no run: vm.sh start first"
    lock_session "$run"
    forget_installer "$run"
    rel="${1:?usage: vm.sh fetch-release <release-id> [nsis|msi]}"
    case "${2:-nsis}" in
      nsis) re='_x64-setup\.exe$' ;;
      msi) re='_x64_.*\.msi$' ;;
      *) die "installer type is nsis or msi, not $2" ;;
    esac
    assets="$(gh api "repos/$REPO/releases/$rel/assets" --paginate --jq '.[] | "\(.id) \(.size) \(.name)"')" ||
      die "release $rel not readable: check the id (gh api repos/$REPO/releases)"
    match="$(awk -v re="$re" '$3 ~ re' <<< "$assets")"
    [ "$(grep -c . <<< "$match")" = 1 ] || die "expected one asset matching $re in release $rel, found: ${match:-none}"
    read -r aid size name <<< "$match"
    dir="$(new_installer_dir "$run")"
    gh api -H 'Accept: application/octet-stream' "repos/$REPO/releases/assets/$aid" > "$dir/$name"
    [ "$(stat -c %s "$dir/$name")" = "$size" ] || die "$name: got $(stat -c %s "$dir/$name") bytes, the API says $size"
    ledger_set "$run" INSTALLER "$dir/$name"
    report "$run" "FETCHED release=$rel asset=$aid file=$name sha=$(sha256sum "$dir/$name" | cut -c1-16)"
    echo "INSTALLER $dir/$name (release $rel, asset $aid)"
    ;;
  serve)
    run="$(resolve_run)" || die "no run: vm.sh start first"
    lock_session "$run"
    exe="$(ledger_get "$run" INSTALLER)"; [ -n "$exe" ] || die "vm.sh fetch first"
    stop_server "$run"
    setsid python3 -I -m http.server "$PORT" --bind "$DICTUS_HTTP_HOST" --directory "$(dirname "$exe")" \
      < /dev/null > "$run/http.log" 2>&1 9>&- &
    ledger_set "$run" HTTP "$(pid_ref $!)"
    sleep 1
    url="http://$DICTUS_HTTP_HOST:$PORT/$(basename "$exe")"
    ref_alive "$(ledger_get "$run" HTTP)" || die "HTTP server did not start: see $run/http.log"
    curl -fsS --noproxy '*' --retry 5 --retry-connrefused --retry-delay 1 "$url" | cmp -s - "$exe" ||
      die "$url does not serve $exe: see $run/http.log"
    echo "SERVING $url"
    ;;
  install)
    run="$(resolve_run)" || die "no run"
    lock_session "$run"
    ledger_set "$run" APP_EXE "" # a failed install must not leave the previous app to launch
    : > "$run/vm-install.txt"
    installer="$(ledger_get "$run" INSTALLER)"; [ -n "$installer" ] || die "vm.sh fetch or fetch-release first"
    file="$(basename "$installer")"
    # A new path per install: the file whose sha256 is checked is the one that is installed.
    guest="C:\\Users\\Public\\$(date +%s)-$$-$file"
    out="$(gexec "\$ErrorActionPreference = 'Stop'; Invoke-WebRequest -UseBasicParsing 'http://$DICTUS_HTTP_HOST:$PORT/$file' -OutFile '$guest'; 'SHA256 ' + (Get-FileHash -Algorithm SHA256 '$guest').Hash; exit 0" 300)" ||
      die "download in the guest failed (vm.sh serve first?): $out"
    want="$(sha256sum "$installer" | cut -c1-64)"
    got="$(tr -d '\r' <<< "$out" | sed -n 's/^SHA256 //p' | tr 'A-F' 'a-f')"
    [ "$got" = "$want" ] || die "the guest got another file than $installer: sha256 ${got:-none}, expected $want"
    # Dictus is single-instance: an old one still running would take over the next launch.
    gexec "\$ErrorActionPreference = 'Stop'; \$p = Get-Process dictus -ErrorAction SilentlyContinue; if (\$p) { \$p | Stop-Process -Force; \$p | Wait-Process -Timeout 30 }; exit 0" 60 > /dev/null ||
      die "a running dictus.exe does not stop in the guest"
    t0="$(date +%s)"
    case "$file" in
      *.msi)
        # Per-machine: needs admin, so SYSTEM through the guest agent, not the limited token of a task
        # as dictus. Start-Process -Wait returns when msiexec has finished; 3010 is success + reboot.
        exe="$MSI_EXE"
        gexec "\$p = Start-Process msiexec.exe -ArgumentList '/i','$guest','/qn','/norestart','/l*v','C:\\Users\\Public\\dictus-msi.log' -Wait -PassThru; 'msiexec exit ' + \$p.ExitCode; if (\$p.ExitCode -in 0,3010) { exit 0 } else { exit 1 }" 300 \
          > "$run/vm-install.txt" || { cat "$run/vm-install.txt" >&2; die "msiexec failed: see $run/vm-install.txt (log in the guest: C:\Users\Public\dictus-msi.log)"; }
        ;;
      *.exe)
        # dictus.exe appears before the installer has finished writing (a launch then fails with
        # 0x80070020, sharing violation): wait for the install task itself to end.
        exe="$NSIS_EXE"
        as_user DictusVerifyInstall "$guest" '/S'
        file_s=""
        while :; do
          st="$(task_state DictusVerifyInstall)"
          if [ -z "$file_s" ] && gexec "if (Test-Path '$exe') { exit 0 } else { exit 1 }" 30 > /dev/null 2>&1; then
            file_s="$(($(date +%s) - t0))"
          fi
          case "$st" in
            "Ready 0x00000000") break ;;
            Ready\ 0x00041303 | Running* | Queued*) ;;
            *) echo "$st" > "$run/vm-install.txt"; die "install task DictusVerifyInstall ended with $st (State LastTaskResult)" ;;
          esac
          [ $(($(date +%s) - t0)) -lt 300 ] || die "install task DictusVerifyInstall still '$st' after 5 min"
          sleep 5
        done
        echo "task done $st after $(($(date +%s) - t0))s; dictus.exe present after ${file_s:-?}s" > "$run/vm-install.txt"
        ;;
      *) die "unknown installer type: $file" ;;
    esac
    gexec "if (Test-Path '$exe') { exit 0 } else { exit 1 }" 30 > /dev/null 2>&1 || die "installer finished but there is no $exe"
    ledger_set "$run" APP_EXE "$exe"
    report "$run" "INSTALLED $file in $(($(date +%s) - t0))s ($(head -1 "$run/vm-install.txt"))"
    echo "INSTALLED $exe"
    ;;
  launch)
    run="$(resolve_run)" || die "no run"
    exe="$(ledger_get "$run" APP_EXE)"; [ -n "$exe" ] || die "vm.sh install first"
    : > "$run/vm-process.txt"
    as_user DictusVerifyLaunch "$exe"
    sleep 30
    out="$(gexec "Get-Process dictus -ErrorAction SilentlyContinue | Select-Object Id,SessionId,MainWindowTitle | Format-Table -HideTableHeaders" 60 || true)"
    echo "$out" > "$run/vm-process.txt"
    pid="$(awk 'NF >= 2 && $1 ~ /^[0-9]+$/ {print $1; exit}' <<< "$out")"
    if [ -z "$pid" ]; then
      st="$(task_state DictusVerifyLaunch)"
      echo "task DictusVerifyLaunch: $st" >> "$run/vm-process.txt"
      report "$run" "LAUNCH FAILED task DictusVerifyLaunch $st"
      die "dictus.exe is not running 30 s after launch; task DictusVerifyLaunch State/LastTaskResult: ${st:-unknown}"
    fi
    report "$run" "RUNNING pid=$pid"
    echo "RUNNING pid=$pid ($run/vm-process.txt)"
    ;;
  app)
    run="$(resolve_run)" || die "no run"
    exe="$(ledger_get "$run" APP_EXE)"; [ -n "$exe" ] || die "vm.sh install first"
    as_user DictusVerifyApp "$exe" "$1" > /dev/null
    report "$run" "APP $1"
    echo "APP $1"
    ;;
  ps) gexec "$1" "${2:-600}" ;;
  *) die "unknown command $cmd" ;;
esac
