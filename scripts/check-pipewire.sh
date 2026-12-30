#!/usr/bin/env bash
# Run from the workspace root after building with --release --features audio.
# Use a private daemon with policy only. No ALSA or Bluetooth device monitors.
set -euo pipefail

for tool in pipewire wireplumber pw-cli pw-record pw-dump pw-link python3 dbus-run-session timeout; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
if [[ ${1:-} != --isolated ]]; then
    exec dbus-run-session -- bash "$0" --isolated "$@"
fi
shift
if [[ $# -gt 1 || ( $# -gt 0 && $1 != --play && $1 != --mcp && $1 != --vst3 && $1 != --pairs && $1 != --return ) ]]; then
    echo "Usage: $0 [--play|--mcp|--vst3|--pairs|--return]" >&2
    exit 1
fi
binary=./target/release/rindra
test -x "$binary" || { echo "Build the release audio binary first." >&2; exit 1; }
tmp=$(mktemp -d)
children=()
mode=${1:-}
unset RINDRA_TEST_MCP
if [[ $mode == --mcp ]]; then
    export RINDRA_TEST_MCP=./target/release/rindra-mcp
    test -x "$RINDRA_TEST_MCP" || { echo "Build rindra-mcp in release mode first." >&2; exit 1; }
    mode=--play
fi
cleanup() {
    local status=$?
    for pid in "${children[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait || true
    if [[ ( $mode == --return || $mode == --vst3 ) && $status -ne 0 ]]; then
        evidence=$(mktemp -d "target/rindra-${mode#--}.XXXXXX")
        find "$tmp" -maxdepth 1 -type f \( -name '*.log' -o -name '*.f32' -o -name attack-ms \) \
            -exec cp -t "$evidence" {} +
        echo "Saved $mode recordings and logs in $evidence" >&2
    fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT
unset PIPEWIRE_REMOTE PIPEWIRE_CORE PIPEWIRE_CONFIG_DIR PIPEWIRE_CONFIG_NAME
export PIPEWIRE_RUNTIME_DIR="$tmp" XDG_RUNTIME_DIR="$tmp" XDG_STATE_HOME="$tmp"
export XDG_CONFIG_HOME="$tmp" GIO_USE_VFS=local

rate=48000
if [[ $mode == --vst3 ]]; then
    rate=${RINDRA_TEST_VST3_RATE:-48000}
    [[ $rate == 48000 || $rate == 44100 ]] || { echo "Choose 44100 or 48000 Hz." >&2; exit 1; }
    # Change only this test daemon. Keep playback and recording at the same rate.
    mkdir -p "$tmp/pipewire/pipewire.conf.d"
    echo "context.properties = { default.clock.rate = $rate }" >"$tmp/pipewire/pipewire.conf.d/rate.conf"
fi

pipewire >"$tmp/pipewire.log" 2>&1 &
children+=("$!")
for _ in {1..100}; do
    if [[ -S "$tmp/pipewire-0" ]]; then break; fi
    sleep 0.05
done
test -S "$tmp/pipewire-0" || { cat "$tmp/pipewire.log" >&2; exit 1; }
wireplumber -p policy >"$tmp/policy.log" 2>&1 &
children+=("$!")
wait_for_port() {
    for _ in {1..50}; do
        if pw-link -l -i -o | grep -F "$1" >/dev/null; then return 0; fi
        sleep 0.05
    done
    echo "PipeWire port missing: $1" >&2
    return 1
}

channels=2
positions="FL FR"
last=FR
pair=1
frames=128
if [[ $mode == --return ]]; then
    command -v pw-play >/dev/null || { echo "Missing pw-play" >&2; exit 1; }
    frames=${RINDRA_TEST_RETURN_FRAMES:-256}
elif [[ $mode == --vst3 ]]; then
    frames=${RINDRA_TEST_VST3_FRAMES:-128}
fi
if [[ $mode == --return || $mode == --vst3 ]] && command -v pw-top >/dev/null; then
    stdbuf -oL pw-top --batch-mode >"$tmp/graph.log" 2>&1 &
    children+=("$!")
fi
if [[ $mode == --pairs || $mode == --return ]]; then
    channels=4
    positions="FL FR RL RR"
    last=RR
    pair=2
fi
create_sink() {
    pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$1 node.description=$1 media.class=Audio/Sink audio.channels=$channels audio.position=[ $positions ] object.linger=true }"
    wait_for_port "$1:playback_$last"
}
create_sink rindra-test-sink
id=pipewire:rindra-test-sink
# Refuse to send even a test tone if the server has any other output.
[[ $("$binary" outputs | grep '^  pipewire:') == "  $id" ]] || exit 1
record() {
    pw-record --raw --target "${2:-rindra-test-sink}" --rate "$rate" --format f32 \
        --channels "$channels" --channel-map "${positions// /,}" \
        --properties="{ stream.capture.sink=true stream.dont-remix=true node.dont-reconnect=true node.name=capture-$1 }" \
        - >"$tmp/$1.f32" &
    recorder=$!
    children+=("$recorder")
    wait_for_port "capture-$1:input_$last"
}
finish_recording() {
    # A recorder can also exit when its sink is deliberately removed.
    kill -INT "$1" 2>/dev/null || true
    wait "$1" || true
    unset 'children[-1]'
}

record monitor
timeout 10s "$binary" check "$id" --tone --frames "$frames" --pair "$pair"
finish_recording "$recorder"

python3 - "$tmp/monitor.f32" "$channels" "$rate" <<'PY'
from array import array
from pathlib import Path
import sys

data = array("f", Path(sys.argv[1]).read_bytes())
channels = int(sys.argv[2])
rate = int(sys.argv[3])
if len(data) % channels or any(any(data[i::channels]) for i in range(channels - 2)):
    sys.exit("Unexpected audio outside the selected pair or partial frame")
starts = []
for index in range(channels - 2, channels):
    channel = data[index::channels]
    active = [i for i, sample in enumerate(channel) if abs(sample) > 1e-6]
    if not active or not 0.0099 < max(map(abs, channel)) <= 0.01001:
        sys.exit("Missing tone or incorrect peak")
    if abs(active[-1] - active[0] - rate * 2 // 5) > 8:
        sys.exit("Incorrect burst duration")
    starts.append(active[0])
if starts[1] - starts[0] != rate * 3 // 4:
    sys.exit("Incorrect channel order or separation")
print("PASS stereo level, duration and channel order")
PY

if [[ $mode == --play ]]; then
    record keyboard
    RINDRA_TEST_PLAYER="$binary" timeout 60s cargo test --locked --release -p rindra \
        --features audio,midi private_keyboard_performance -- --ignored --nocapture 2>&1 | tee "$tmp/player.log"
    finish_recording "$recorder"
    python3 scripts/check-keyboard.py "$tmp/keyboard.f32" "$tmp/player.log"
fi

if [[ $mode == --vst3 ]]; then
    export RINDRA_TEST_SYNTH="${RINDRA_TEST_SYNTH:-/usr/lib/vst3/Nekobi.vst3}"
    test -e "$RINDRA_TEST_SYNTH" || { echo "Set RINDRA_TEST_SYNTH to an absolute synth bundle path." >&2; exit 1; }
    export RINDRA_TEST_MARKER="$tmp/attack-ms"
    record live
    RINDRA_TEST_PLAYER="$binary" RINDRA_TEST_VST3_FRAMES="$frames" \
        timeout 60s cargo test --locked --release -p rindra --features audio,midi \
        private_vst3_performance -- --ignored --nocapture 2>&1 | tee "$tmp/player.log"
    finish_recording "$recorder"
    grep -q "VST3 worker delay · $frames frames at $rate Hz" "$tmp/player.log"
    python3 scripts/check-live.py "$tmp/live.f32" "$RINDRA_TEST_MARKER" "$rate" 2>&1 | tee "$tmp/recording.log"
fi

if [[ $mode == --return ]]; then
    record console
    RINDRA_TEST_PLAYER="$binary" RINDRA_TEST_RETURN_FRAMES="$frames" \
        timeout 60s cargo test --locked --release -p rindra --features audio,midi \
        private_console_return -- --ignored --nocapture 2>&1 | tee "$tmp/player.log"
    finish_recording "$recorder"
    python3 scripts/check-return.py "$tmp/console.f32"
    exit 0
fi

create_sink rindra-spare
node=$(pw-dump | python3 -c 'import json,sys
print(next(n["id"] for n in json.load(sys.stdin)
           if n.get("info", {}).get("props", {}).get("node.name") == "rindra-test-sink"))')
if [[ $mode == --pairs ]]; then
    # An invalid device assignment must fail before even trying to open MIDI.
    if "$binary" play "$id" missing-input --pair 3 monitor >"$tmp/invalid.log" 2>&1; then exit 1; fi
    grep -q 'Cannot use pair 3' "$tmp/invalid.log"
    record pairs
    original=$recorder
    record spare rindra-spare
    export RINDRA_TEST_MARKER="$tmp/remove-sink"
    (
        # Bound the wait even if the test is filtered out or fails to start.
        for _ in {1..3000}; do
            if [[ -e $RINDRA_TEST_MARKER ]]; then break; fi
            sleep 0.02
        done
        test -e "$RINDRA_TEST_MARKER" || exit 1
        pw-cli destroy "$node"
    ) &
    remover=$!
    children+=("$remover")
    RINDRA_TEST_PLAYER="$binary" timeout 60s cargo test --locked --release -p rindra \
        --features audio,midi private_output_pairs -- --ignored --nocapture
    wait "$remover"
    unset 'children[-1]'
    finish_recording "$recorder"
    finish_recording "$original"
    if ! python3 scripts/check-pairs.py "$tmp/pairs.f32" "$tmp/spare.f32"; then
        # Keep the evidence from intermittent failures before cleanup runs.
        evidence=$(mktemp -d target/rindra-pairs.XXXXXX)
        cp "$tmp"/{pairs.f32,spare.f32,pipewire.log,policy.log} "$evidence/"
        echo "Saved failed recordings and daemon logs in $evidence" >&2
        exit 1
    fi
else
    timeout 10s "$binary" check "$id" --frames "$frames" >"$tmp/disconnect.log" 2>&1 &
    probe=$!
    children+=("$probe")
    wait_for_port "rindra:output_FL"
    sleep 0.25
    pw-cli destroy "$node"
    if wait "$probe"; then echo "Unexpected success after output removal" >&2; exit 1; fi
    unset 'children[-1]'
    cat "$tmp/disconnect.log"
    grep -Eq 'Output lost|stopped responding' "$tmp/disconnect.log"
fi
if "$binary" check "$id" >"$tmp/reopen.log" 2>&1; then exit 1; fi
grep -q 'is unavailable' "$tmp/reopen.log"
echo "PASS disconnect and missing output with a second sink available"
