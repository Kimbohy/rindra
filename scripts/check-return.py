"""Check the isolated 48 kHz recording of the monitor-only return."""
from array import array
from itertools import groupby
from math import cos, hypot, pi, sin
from pathlib import Path
import sys

data = array("f", Path(sys.argv[1]).read_bytes())
if not data or len(data) % 4 or any(not abs(v) <= 0.046 for v in data):
    sys.exit("Expected a finite four-channel recording")
main = data[::4]
if main != data[1::4]:
    sys.exit("The two Main channels differ")

# Compare every Main sample to the isolated A4 oscillator, including its
# four-millisecond attack. Panic is the only expected interruption.
step = round(440 * 2**32 / 48000)
holds = []
start = None
for i, value in enumerate(main):
    if start is None:
        if value == 0:
            continue
        start = i - 1  # the first sample of the sine is zero
    n = i - start
    phase = (n * step % 2**32) >> 21
    expected = 0.025 * min(1, (n + 1) / 192) * sin(2 * pi * phase / 2048)
    if abs(value - expected) > 1e-6:
        if any(main[i:i + 480]):
            sys.exit(f"Unexpected Main signal at frame {i}: {value} vs {expected}")
        holds.append(n)
        start = None
if start is not None or len(holds) != 3 or min(holds) < 24000:
    sys.exit(f"Expected three uninterrupted Main notes ending at Panic, got {holds}")

# Removing the identical instrument feed leaves only the stereo return.
left = [a - b for a, b in zip(data[2::4], main)]
right = [a - b for a, b in zip(data[3::4], main)]
size = 1200
basis = {}
for hz in (3600, 1200, 1600, 1800, 2200):
    phase = [2 * pi * hz * n / 48000 for n in range(size)]
    basis[hz] = list(map(cos, phase)), list(map(sin, phase))


def tone(samples):
    if not any(samples):
        return 0
    for hz, (c, s) in basis.items():
        x = sum(a * b for a, b in zip(samples, c))
        y = sum(a * b for a, b in zip(samples, s))
        level = 2 * hypot(x, y) / size
        if hz == 3600 and level > 0.001:
            sys.exit("Captured the unselected input pair or spare source")
        if 0.0199 < level < 0.0201:
            return hz
    return None


def windows():
    for i in range(0, len(main) - size + 1, size):
        end = i + size
        yield any(main[i:end]), tone(left[i:end]), tone(right[i:end])


# Consecutive states of at least 125 ms exclude partial transition windows.
states = [state for state, run in groupby(windows()) if len(list(run)) >= 5]
silent = (False, 0, 0)
keys = (True, 0, 0)
original = (False, 1200, 1600)
both = (True, 1200, 1600)
expected = [original, both, keys, both, original, both, keys, silent, keys,
            (True, 1800, 2200), (False, 1800, 2200), silent]
if states and states[0] == silent:
    states.pop(0)
if states != expected:
    sys.exit(f"Unexpected console performance: {states}")
print(f"PASS console pair, mute, Panic, loss, manual retry and Main isolation · {holds} held frames")
