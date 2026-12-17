"""Verify separate Main and Monitor notes before and after device loss."""
from array import array
from itertools import groupby
from math import cos, hypot, pi, sin
from pathlib import Path
import sys

# At 48 kHz these 25 ms windows contain exactly 11 A4 or 22 A5 cycles.
size = 1200
basis = {}
for note, cycles in (("A4", 11), ("A5", 22)):
    angles = [2 * pi * cycles * i / size for i in range(size)]
    basis[note] = list(map(cos, angles)), list(map(sin, angles))


def classify(samples, expected):
    if not any(samples):
        return "silent"
    level = 0
    for note, (c, s) in basis.items():
        x = sum(a * b for a, b in zip(samples, c))
        y = sum(a * b for a, b in zip(samples, s))
        amplitude = 2 * hypot(x, y) / size
        if note != expected and amplitude > 0.001:
            sys.exit(f"Unexpected {note} on the {expected} pair")
        if note == expected:
            level = amplitude
    return expected if 0.024 < level < 0.026 else "transition"


def verify(path, main):
    data = array("f", Path(path).read_bytes())
    if not data or len(data) % 4 or any(not abs(v) <= 0.0251 for v in data):
        sys.exit("Expected a bounded four-channel recording")
    for i in (0, 2):
        left, right = data[i::4], data[i + 1::4]
        if left != right:
            mismatches = [n for n, (a, b) in enumerate(zip(left, right)) if a != b]
            sys.exit(
                f"{Path(path).name} pair {i // 2 + 1} has {len(mismatches)} unequal frames "
                f"from {mismatches[0]} to {mismatches[-1]} of {len(left)}"
            )
    audience, monitor = data[main::4], data[2 - main::4]
    windows = [
        (classify(audience[i:i + size], "A4"), classify(monitor[i:i + size], "A5"))
        for i in range(0, len(audience) - size + 1, size)
    ]
    both = ("A4", "A5")
    stable = [state for state, run in groupby(windows) if len(list(run)) >= 5]
    if stable and stable[-1] == ("silent", "silent"):
        stable.pop()
    expected = [("silent", "silent"), both, ("silent", "A5"), both, ("A4", "silent"), both]
    if stable != expected:
        sys.exit(f"Unexpected output states on {path}: {stable}")


verify(sys.argv[1], 0)
verify(sys.argv[2], 2)
print("PASS independent Main and Monitor, live mutes, output loss and explicit pair swap")
