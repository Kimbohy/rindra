"""Check the recorded Nekobi fault sequence in the private PipeWire test."""
from array import array
from itertools import groupby
from math import cos, hypot, isfinite, sin, tau
from pathlib import Path
import sys

stereo = array("f", Path(sys.argv[1]).read_bytes())
rate = int(sys.argv[3]) if len(sys.argv) > 3 else 48000
left = stereo[::2]
if not left or left != stereo[1::2] or not all(isfinite(v) and abs(v) < 0.25 for v in left):
    sys.exit("Expected finite unclipped dual mono")

# Measure relative to the first audible attack. Startup and Rust test build
# time vary. Admitting the low key or soft attack shifts the entire sequence.
start = next((i for i, x in enumerate(left) if abs(x) > 1e-5), None)
if start is None or len(left) < start + 2 * rate:
    sys.exit("Missing or short performance")


def frame_at(ms):
    return start + ms * rate // 1000


def section(begin_ms, end_ms):
    return left[frame_at(begin_ms):frame_at(end_ms)]


def spectrum(begin_ms):
    """Measure sinusoidal amplitude in a 180 ms Hann window."""
    samples = section(begin_ms, begin_ms + 180)
    n = len(samples)
    if n != 180 * rate // 1000:
        sys.exit("Short pitch measurement")
    weighted = [v * (1 - cos(tau * i / n)) for i, v in enumerate(samples)]

    def level(hz):
        step = tau * hz / rate
        x = sum(v * cos(step * i) for i, v in enumerate(weighted))
        y = sum(v * sin(step * i) for i, v in enumerate(weighted))
        return 2 * hypot(x, y) / n

    return level


def check_pitch(ms, note, expected, frequencies):
    level = spectrum(ms)
    measured = max(frequencies, key=level)
    if level(measured) < 0.004:
        sys.exit(f"Missing {note}")
    if abs(measured - expected) > 2:
        sys.exit(f"Expected {note} ({expected} Hz) at {rate} Hz, measured near {measured} Hz")
    print(f"PASS {note} near {measured} Hz at {rate} Hz")
    return measured


# One instrument, all three, one frozen, then one killed. A missing worker
# interval at 128 frames is long enough to detect even inside a loud note.
markers = map(int, Path(sys.argv[2]).read_text().split())
attack, departing, shared_note, returning, reduced, remembered, restored = markers
hold = section(50, attack + 300)
longest = 0
frame = frame_at(50)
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

# Check absolute pitch before measuring intervals. Layers running sharp
# together can still produce a perfect fifth and octave.
reference = check_pitch(60, "initial C4 (D4 −2)", 261.63, range(250, 301))

# The shared C5 becomes G4 on layer 2 and stays C5 on layer 3. The live
# +5 applies only to fresh global notes. C4's own second harmonic stays
# below the threshold used to identify the extra octave voice.
fixed = reference * 2 ** (7 / 12)
octave = reference * 2
for ms, expect_fixed, expect_octave in [
    (360, True, True), (660, False, True), (960, False, False),
    (attack - 220, False, False), (attack + 60, True, False),
]:
    level = spectrum(ms)
    notes = [level(hz) for hz in (reference, fixed, octave)]
    if [v > 0.0025 for v in notes] != [True, expect_fixed, expect_octave]:
        sys.exit(f"Unexpected held, fixed and bypassed levels at {ms} ms: {notes}")
check_pitch(attack + 720, "A4 after Panic (E4 +5)", 440, range(420, 501))
print(f"PASS saved splits, velocity, per-layer transpose, stall, exit, retry and Panic · longest silence during hold {longest} frames")


def peak_after_retry(begin, end):
    samples = section(attack + begin, attack + end)
    if len(samples) < (end - begin) * rate // 1000:
        sys.exit("Short recording after retry")
    return max(map(abs, samples))


# Three C5 strikes on input 2, each held for 150 ms. Leave margins
# for scheduling jitter. Nekobi can decay slowly after the shared lift.
strikes = [peak_after_retry(t + 40, t + 120) for t in (1350, 2025, 3725)]
own = peak_after_retry(1660, 1880)
shared = peak_after_retry(2330, 2540)
after_lift = peak_after_retry(3990, 4190)
if min(strikes) < 0.001 or own > 1e-5 or shared < 0.001 or after_lift > 1e-5:
    sys.exit(f"Unexpected pedal response · attacks {strikes}, release peaks {own}, {shared}, {after_lift}")
print(f"PASS shared pedal after retry · release peaks with own {own:.5f}, shared {shared:.5f}, fresh note after lift {after_lift:.5f}")

# Identical E4 attacks, 400 ms apart. Compare the first attack with the
# skipped marker, both endpoints and the newly armed manual level.
fader = [peak_after_retry(t + 60, t + 190) for t in range(4400, 6400, 400)]
if min(fader) < 0.0001:
    sys.exit(f"Missing MIDI fader attack: {fader}")
ratios = [level / fader[0] for level in fader[1:]]
expected = [1, 10 ** (-12 / 20), 10 ** (12 / 20), 1]
if any(abs(r / target - 1) > 0.05 for r, target in zip(ratios, expected)):
    sys.exit(f"Unexpected MIDI fader levels: {fader}, ratios {ratios}")
print("PASS MIDI Pickup · relative peaks at contact, low, high and manual edit",
      [round(r, 4) for r in ratios])

# Sweeping the already assigned CC during Learn must hold the manual level.
# Cancel at 127, move to 100, then cross the marker and go to the low end.
learn = [peak_after_retry(t + 60, t + 190) / fader[0] for t in (6400, 6800, 7200)]
expected = [1, 1, 10 ** (-12 / 20)]
if any(abs(r / target - 1) > 0.05 for r, target in zip(learn, expected)):
    sys.exit(f"Unexpected MIDI Learn levels: {learn}")
print("PASS MIDI Learn · relative peaks during preview, after cancel and after Pickup",
      [round(r, 4) for r in learn])

# Compare both sides of each change and look for a missing audio block
# across the boundary. The shared layer reaches Main via the quieter group.
for ms, hz, name in [(departing, 349.23, "departing F4"), (shared_note, 392, "shared G4")]:
    levels = [spectrum(ms + offset)(hz) for offset in (40, 360)]
    if min(levels) < 0.0025:
        sys.exit(f"Lost {name} across scene change at {ms} ms · levels {levels}")
    for quiet, run in groupby(section(ms + 40, ms + 540), lambda x: abs(x) < 1e-7):
        if quiet and sum(1 for _ in run) >= 128:
            sys.exit(f"Gap in {name} across scene change")
    print(f"PASS {name} across scene change · levels {[round(v, 5) for v in levels]}")
if max(map(abs, section(departing + 970, departing + 1150))) > 1e-5:
    sys.exit("Departing instrument did not release or played a fresh note in scene 2")
check_pitch(returning + 60, "fresh C4 after unavailable scene", 261.63, range(250, 361))

# Scene 1 remembers +5. Scene 3 returns to its own starting pitch and saved
# Main level after an unsaved 12 dB reduction and a temporary +7 shift.
check_pitch(remembered + 60, "remembered F4 (C4 +5)", 349.23, range(230, 411))
check_pitch(restored + 60, "restored C4", 261.63, range(230, 411))
levels = [spectrum(t + 60)(261.63) for t in (returning, reduced, restored)]
ratios = [v / levels[0] for v in levels[1:]]
if any(abs(r / target - 1) > 0.05 for r, target in zip(ratios, [10 ** (-12 / 20), 1])):
    sys.exit(f"Unexpected scene Main levels: {levels}")
print("PASS scene Main recall off · relative C4 levels after edit and return",
      [round(r, 4) for r in ratios])
