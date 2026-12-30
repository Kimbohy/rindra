"""Check a virtual performance recorded at 48 kHz by check-pipewire.sh."""
from array import array
from itertools import groupby
from math import cos, hypot, log10, pi, sin
from pathlib import Path
import sys

stereo = array("f", Path(sys.argv[1]).read_bytes())
left = stereo[::2]
if left != stereo[1::2] or not left or max(map(abs, left)) > 0.051:
    sys.exit("Expected a bounded dual-mono performance")

# Each 25 ms window holds exactly 11 or 22 periods of the two test notes.
size = 1200
angles = [2 * pi * i / size for i in range(size)]
basis = [([cos(n * a) for a in angles], [sin(n * a) for a in angles]) for n in (11, 22)]


def classify(window):
    def magnitude(c, s):
        x = sum(a * b for a, b in zip(window, c))
        y = sum(a * b for a, b in zip(window, s))
        return 2 * hypot(x, y) / size

    a4, a5 = [magnitude(c, s) for c, s in basis]
    if max(map(abs, window)) < 1e-6:
        return "silence"
    if 0.024 < a4 < 0.026 and a5 < 0.001:
        return "A4"
    if 0.024 < a4 < 0.026 and 0.024 < a5 < 0.026:
        return "both"
    if a4 < 0.001 and 0.024 < a5 < 0.026:
        return "A5"
    if a4 < 0.001 and 0.0024 < a5 < 0.0026:
        return "attenuated A5"
    if a4 < 0.001 and 0.012 < a5 < 0.013:
        return "soft A5"
    return "transition"


windows = range(0, len(left) - size + 1, size)
stable = []
peaks = []
for label, run in groupby(windows, lambda i: classify(left[i:i+size])):
    offsets = list(run)
    if len(offsets) >= 5:
        stable.append(label)
        # The middle window excludes gain ramps and note transitions.
        i = offsets[len(offsets) // 2]
        peaks.append(max(map(abs, left[i:i+size])))
expected = [
    "silence", "A4", "both", "A5", "attenuated A5", "silence", "A5",
    "silence", "soft A5", "silence",
]
if stable != expected:
    sys.exit(f"Unexpected MIDI performance: {stable}")
print("PASS monitor selection, live send and mute, sustain, overlap, unplug, panic, octave transpose, velocity and release")


# Older recordings can still be checked without a player log.
if len(sys.argv) == 2:
    sys.exit(0)

# Each stable state between startup and final release has one CLI reading.
# The two recorded channels were checked for equality above.
prefix = "Output phones · pair 1 (channels 1–2) · "
readings = [line.removeprefix(prefix).removeprefix("muted · ")
            for line in Path(sys.argv[2]).read_text().splitlines() if line.startswith(prefix)]
if len(readings) != len(stable) - 2:
    sys.exit(f"Expected one meter reading per performance state, got {readings}")
for label, peak, reading in zip(stable[1:-1], peaks[1:-1], readings):
    if peak == 0:
        expected_level = "silent"
    else:
        db = 20 * log10(peak)
        expected_level = f"L {db:.1f} dBFS · R {db:.1f} dBFS"
    if reading != expected_level:
        sys.exit(f"{label} recorded {expected_level}, meter reported {reading}")
print(f"PASS {len(readings)} stereo meter readings match the recorded peaks")
