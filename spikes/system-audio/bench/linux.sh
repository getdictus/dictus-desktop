#!/usr/bin/env bash
# Linux bench for the spike, on a private PipeWire + WirePlumber + pipewire-pulse in <work>.
# The private stack loads no ALSA, Bluetooth or camera monitor: it never opens a sound card and
# never reaches the session's own PipeWire (own XDG_RUNTIME_DIR, HOME and D-Bus).
#
#   linux.sh up <work>                         start the stack, a sink "spike_speakers" (default
#                                              sink) and a virtual mic "spike_mic" (default source)
#   linux.sh run <work> <bin> <secs> <me.wav> <others.wav>
#                                              build looped feeds with a 3 kHz marker every 30 s,
#                                              play them into the mic and the sink, record, analyze
#   linux.sh down <work>                       stop every process this bench started
#
# The feeds are 16 kHz mono WAV clips. Nothing is printed from them except levels.
set -euo pipefail
cmd="${1:?usage: linux.sh up|run|down <work> ...}"
W="$(realpath "${2:?work dir}")"
export PATH=/usr/bin:/bin HOME="$W/home" XDG_RUNTIME_DIR="$W/run" XDG_CONFIG_HOME="$W/home/.config" \
  XDG_STATE_HOME="$W/home/.state" DBUS_SESSION_BUS_ADDRESS="unix:path=$W/run/bus" PIPEWIRE_LOG_SYSTEMD=false
PIDS="$W/pids"

spawn() {
  setsid "$@" < /dev/null >> "$W/stack.log" 2>&1 &
  echo "$! $1" >> "$PIDS"
}

node_id() {
  pw-dump | python3 -I -c "import json,sys; print(next(o['id'] for o in json.load(sys.stdin) if o.get('type')=='PipeWire:Interface:Node' and o['info']['props'].get('node.name')=='$1'))"
}

case "$cmd" in
  up)
    mkdir -p "$W/run" "$W/home/.config/wireplumber/main.lua.d" "$W/home/.config/wireplumber/bluetooth.lua.d"
    chmod 700 "$W/run"
    # libpulse creates this cookie on first use; the pure-Rust client in cpal does not, and
    # pipewire-pulse rejects an empty one (AUTH: invalid argument).
    mkdir -p "$W/home/.config/pulse"
    head -c 256 /dev/urandom > "$W/home/.config/pulse/cookie"
    echo 'alsa_monitor.enabled = false v4l2_monitor.enabled = false libcamera_monitor.enabled = false' \
      > "$W/home/.config/wireplumber/main.lua.d/51-spike-no-devices.lua"
    echo 'bluez_monitor.enabled = false bluez_midi_monitor.enabled = false' \
      > "$W/home/.config/wireplumber/bluetooth.lua.d/51-spike-no-devices.lua"
    spawn dbus-daemon --session --nofork --address="$DBUS_SESSION_BUS_ADDRESS"
    until [ -S "$W/run/bus" ]; do sleep 0.2; done
    spawn pipewire
    until [ -S "$W/run/pipewire-0" ]; do sleep 0.2; done
    spawn wireplumber
    spawn pipewire-pulse
    until [ -S "$W/run/pulse/native" ]; do sleep 0.2; done
    pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=spike_speakers
      node.description="Spike speakers" media.class=Audio/Sink audio.position=[FL FR] object.linger=true }' > /dev/null
    spawn pw-loopback -n spike_mic_loop -c 1 -m '[ MONO ]' \
      --capture-props='media.class=Audio/Sink node.name=spike_mic_in node.description="Spike mic feed"' \
      --playback-props='media.class=Audio/Source node.name=spike_mic node.description="Spike mic"'
    sleep 2
    wpctl set-default "$(node_id spike_speakers)"
    wpctl set-default "$(node_id spike_mic)"
    devices="$(pw-dump | python3 -I -c "import json,sys; print(sum(o.get('type')=='PipeWire:Interface:Device' for o in json.load(sys.stdin)))")"
    [ "$devices" = 0 ] || { echo "error: $devices device(s) in the private graph" >&2; exit 1; }
    echo "STACK UP devices=0"
    wpctl status | sed -n '/^Audio/,/^Video/p' | grep -E 'Sinks|Sources|\*' || true
    ;;
  run)
    bin="$(realpath "$3")" secs="$4" me_clip="$(realpath "$5")" others_clip="$(realpath "$6")"
    out="$W/out"; feeds="$W/feeds"; mkdir -p "$out" "$feeds"
    feed() {
      ffmpeg -loglevel error -y -stream_loop -1 -i "$1" \
        -f lavfi -i "aevalsrc=exprs='0.5*sin(2*PI*3000*t)*lt(mod(t\,30)\,0.1)':s=16000" \
        -filter_complex "[0:a]aresample=16000,pan=mono|c0=c0,volume=0.6[v];[v][1:a]amix=inputs=2:normalize=0" \
        -t "$((secs + 10))" -ar 16000 -ac 1 -c:a pcm_s16le "$2"
    }
    feed "$me_clip" "$feeds/me-feed.wav"
    feed "$others_clip" "$feeds/others-feed.wav"
    ffmpeg -loglevel error -y -i "$me_clip" -ar 16000 -ac 1 -c:a pcm_s16le "$feeds/me-ref.wav"
    ffmpeg -loglevel error -y -i "$others_clip" -ar 16000 -ac 1 -c:a pcm_s16le "$feeds/others-ref.wav"
    spawn pw-play --target spike_mic_in "$feeds/me-feed.wav"
    spawn pw-play --target spike_speakers "$feeds/others-feed.wav"
    sleep 1
    "$bin" record --seconds "$secs" --out "$out" 2> "$W/record.log"
    "$bin" analyze --dir "$out" --ref-me "$feeds/me-ref.wav" --ref-others "$feeds/others-ref.wav" > /dev/null
    for f in me others; do
      ffmpeg -loglevel error -y -i "$out/$f.wav" -filter_complex \
        "showwavespic=s=1600x240:colors=0x3b82f6,drawtext=text='$f.wav':x=10:y=10:fontcolor=white:fontsize=24" \
        -frames:v 1 "$out/$f.png"
    done
    ffmpeg -loglevel error -y -i "$out/me.png" -i "$out/others.png" -filter_complex vstack "$out/waveforms.png"
    echo "RUN DONE out=$out"
    ;;
  down)
    [ -f "$PIDS" ] || { echo "nothing to stop"; exit 0; }
    kill $(cut -d' ' -f1 "$PIDS") 2> /dev/null || true
    mv "$PIDS" "$PIDS.stopped"
    echo "STACK DOWN"
    ;;
  *) echo "unknown command $cmd" >&2; exit 2 ;;
esac
