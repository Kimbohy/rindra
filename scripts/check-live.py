"""Check the recorded Nekobi fault sequence in the private PipeWire test."""
from array import array
from itertools import groupby
from math import isfinite
from pathlib import Path
import sys

stereo = array("f", Path(sys.argv[1]).read_bytes())
left = stereo[::2]
if not left or left != stereo[1::2] or not all(isfinite(v) and abs(v) < 0.25 for v in left):
    sys.exit("Expected finite unclipped dual mono")

# Measure relative to the first audible attack. Startup and Rust test build
# time vary. Admitting the low key or soft attack shifts the entire sequence.
start = next((i for i, x in enumerate(left) if abs(x) > 1e-5), None)
if start is None or len(left) < start + 2 * 48000:
    sys.exit("Missing or short performance")


def section(begin_ms, end_ms):
    return left[start + begin_ms * 48:start + end_ms * 48]


# One instrument, all three, one frozen, then one killed. A missing worker
# interval at 128 frames is long enough to detect even inside a loud note.
attack = int(Path(sys.argv[2]).read_text())
hold = section(50, attack + 300)
longest = 0
frame = start + 50 * 48
for quiet, run in groupby(hold, lambda x: abs(x) < 1e-7):
    count = sum(1 for _ in run)
    if quiet and count > longest:
        longest = count
        gap_start = frame
    frame += count
if longest >= 128:
    sys.exit(f"Gap in the surviving note at frame {gap_start}: {longest} silent frames")
peaks = [max(map(abs, section(t, t + 180))) for t in [60, 360, 660, 960]]
if min(peaks) < 0.001 or not peaks[1] > peaks[2] > peaks[3] or peaks[1] < 1.25 * peaks[0]:
    sys.exit(f"Unexpected levels as workers stopped: {peaks}")
# After retry, neither the held C5 nor the fresh out-of-range B4 should
# change the surviving layer. A new C5 should bring back layer 2.
before = max(map(abs, section(attack - 450, attack - 40)))
after = max(map(abs, section(attack + 60, attack + 260)))
if before > 1.1 * peaks[3] or after < 1.15 * before:
    sys.exit(f"Expected the recovered layer only on the fresh C5: {before}, {after}")
if any(section(attack + 420, attack + 580)) or max(map(abs, section(attack + 720, attack + 900))) < 0.001:
    sys.exit("Panic did not silence the rack or the next attack failed")
print(f"PASS saved splits, velocity, stall, exit, retry, fresh attack and Panic · longest silence during hold {longest} frames")
