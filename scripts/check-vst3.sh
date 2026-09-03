#!/usr/bin/env bash
# Linux integration test. Provide one trusted, single-class VST3 that produces
# a signal from its default sound. No device or graphical window is required.
set -euo pipefail
binary=./target/release/rindra
example=${1:-/usr/lib/vst3/ZamVerb.vst3}
[[ -e "$example" && $# -le 1 ]] || { echo "Usage: $0 /path/to/working.vst3" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
ulimit -c 0
# These deliberately incomplete modules fail before handing back a factory.
# They are local test fixtures and never enter a plugin installation directory.
for fault in crash hang; do
    cc -shared -fPIC -x c "-D$fault" -o "$tmp/$fault.vst3" - <<'C'
#include <stdbool.h>
#include <stdlib.h>
#include <unistd.h>
bool ModuleEntry(void *handle) { return true; }
bool ModuleExit(void) { return true; }
void *GetPluginFactory(void) {
#ifdef crash
    abort();
#else
    sleep(60);
    return NULL;
#endif
}
C
done
# Put the good bundle after both failures in the scanner's sorted order.
mkdir "$tmp/z-working"
cp -R -- "$example" "$tmp/z-working/"
result=0
timeout 30s "$binary" scan "$tmp" >"$tmp/output" 2>&1 || result=$?
cat "$tmp/output"
[[ $result == 1 ]]
grep -q 'crash.vst3 · Worker exited unexpectedly' "$tmp/output"
grep -q 'hang.vst3 · Worker timed out' "$tmp/output"
grep -q 'Found 1 VST3 audio classes · 3 bundles checked · 2 errors' "$tmp/output"
id=$(grep -E '^  [[:xdigit:]]{32}$' "$tmp/output" | cut -c3-)
[[ ${#id} == 32 ]]
"$binary" probe "$example" "$id"
echo "PASS native crash, timeout, continued discovery and isolated processing"
