# Step 21 · First implementation contract

[Implementation decisions](implementation-baseline.md) · [Build checks](build-and-release.md) · [Reference sequence](note-trace.csv) · [MIDI design](midi-engine.md)

**Start with the keyboard events.** Prove that a musician can hold notes, change transpose and release them on the correct instruments. A fake clock, two named inputs and test destinations are enough. No plugins, installer, GUI, worker process or audio hardware are needed.

## Offline results · 21 December 2026

Run `cargo run --locked --example first_session` and `cargo test --locked --workspace` from the project root. On Debian 13 with Rust 1.100.1 all 24 tests passed in debug and release. The workspace passed formatting, Clippy and a release build. A cross-check for `x86_64-pc-windows-msvc` covered all targets and compiled the optimized core library. Linking a Windows executable and running the tests on Windows remain pending.

| Coverage | Test source |
|---|---|
| Exact sample sequence, fixed and varying block sizes, boundary changes | [First session](../crates/rindra-core/examples/first_session.rs) |
| Press ownership, device loss, split points, sustain, scenes and 100 switch cycles with 15 simulated destinations | [Routing](../crates/rindra-core/tests/routing.rs) |
| Velocity tables, independent fader markers and Pickup crossing | [Controls](../crates/rindra-core/tests/controls.rs) |
| Queue limits, stale blocks, worker replacement, gain ramps and Panic | [Recovery](../crates/rindra-core/tests/recovery.rs) |

The caller supplies events in sample order, drains each worker's output queue and mixes the requested interval before advancing. A generation change signals a reset independently of queue space. The offline mixer accepts one result per worker per interval. These checks use deterministic data. They provide no evidence of real-time performance or crash containment in separate processes.

## First change

Follow the [workspace transition](build-and-release.md#workspace-transition-at-implementation). Add a dependency-free `rindra-core` package and a small offline test for the trace below. Keep the existing executable as a scaffold. Use ordinary Rust test data. The CSV is a reference for reviewing the inputs and expected events, so a CSV parser is unnecessary.

The first change is complete locally when the trace and block-size check pass, the workspace checks pass on Debian and the source contains no OS, toolkit or plugin types in the core. Record Windows separately. The broader milestone also includes the remaining cases below.

## One sequence with an exact answer

Treat MIDI note 60 as C4. Both keyboards send channel 1. Input A plays piano using global transpose, starting at 0. Its own sustain pedal goes to piano. B plays bass using Custom −12 and ignores A's pedal. Use linear velocity, no splits, one instance per destination and fresh connections. The sample numbers intentionally put events close to interval boundaries. This is a timing test.

Read [the nine rows](note-trace.csv) in order. At 48 kHz use zero-based blocks of 128 frames. An event at the end of one interval belongs to the next. At a boundary, publish the prepared plan before processing that sample's attacks. The transpose row changes the plan and sends no plugin event.

| Sample | Action | Expected behavior |
|---:|---|---|
| 32 | B presses C4 at 64 | Bass starts C3 at 64. |
| 120 | A presses sustain | Piano receives CC64 down. |
| 127 | A presses C4 at 90 | Piano starts C4 at offset 127 in block 0. |
| 128 | Apply +2, then A sends C4 with velocity 0 | Piano receives a C4 release at offset 0 of block 1. The pedal holds it. Bass stays held. |
| 160 | A presses the same C4 at 80 | Piano starts D4 at 80. |
| 256 | A lifts the pedal | Piano receives CC64 up. The old C4 can decay. D4 and bass remain held. |
| 303 | A releases C4 | Piano receives D4 release. |
| 384 | B releases C4 | Bass receives C3 release. All key and pedal ownership is clear. |

Expect eight outgoing messages, including both pedal edges. Compare destination, event, number, value, order and sample. No new attack on transpose, no duplicate release on pedal-up and no events after the final release. The test observes MIDI delivery. A real patch may continue its acoustic decay.

**Block-size check.** Repeat with fixed 64 frames and a variable pattern of 48, 80, 96, 32, 128 and 64 frames. Both split at sample 128. Recalculate block numbers and offsets, keeping the eight outgoing messages at the same absolute samples. In a separate 256-frame case request the change after the block starts. Commit it at 256 so the attack at 160 remains C4 and the release at 303 still targets C4.

## Remaining core milestone

Run these as independent tests. Use in-memory destinations that record events and deterministic sample data. A simulated failure must have an explicit expected outcome.

| Case | Stimulus | Pass condition |
|---|---|---|
| Repeated key | Press C4 twice on one input and release twice. Repeat with the first attack outside the active velocity range. | Pair identical MIDI 1.0 presses oldest first. The skipped press consumes its own release. |
| Input loss | Hold the same note on A and B. Unplug A with its pedal down. Reconnect and inject a late release from the old connection. | Release only A and its pedal recipients. B stays held. The old release cannot affect the new connection. |
| Scene boundary | Sustain piano and switch to strings. Play and release a fresh G before lifting the pedal. | Old piano receives pedal-up. With Immediate, strings receive pedal-down before G. With Next press they wait for an actual lift and new down. |
| Partial scene | Request piano and strings with only piano ready, then a nonempty scene with no ready sounds. | Enter the first scene with a warning. Keep it and its setlist position on the second request. Preserve skipped routes in the project. |
| Velocity and pitch limits | Use the [two-layer example](first-playable.md#the-first-layered-rack) at 79, 80, 90 and 110. Try key 127 at +2. | Strings receive no attack, 1, 37 and 110 respectively. Skip an out-of-range pitch and keep its release from stealing another key. |
| Physical controls | Recall −18 dB with a marker at 32. Move 106 → 33 → 32 → 31. Repeat by skipping over 32 and approaching from below. | Hold −18 dB through contact. At 31 in the first run show −18.2 dB. Each target captures independently. |
| Full queue | Fill a tiny test queue, then inject a release that cannot be delivered. | Signal reset independently, count the loss, suppress affected audio and preserve healthy destinations. No silent loss of a release. |
| Stale worker | Omit interval 41, deliver it during 42, then replace the worker and send an otherwise valid old result. | Suppress 41 only on the failed path. Discard both stale results. Healthy samples stay aligned. Only fresh attacks reach the replacement after confirmation. |
| Panic | Trigger Panic during sustain with a retiring instance, a full queue and buffered audio. | Silence active and retiring paths, invalidate pending events and clear ownership. Preserve the project, transpose and output choice. |

## Moving to real audio

After the offline checks, run [experiment A](technology-review.md#first-experiment-when-implementation-starts) on the available machine. Begin muted, explicitly choose a stereo pair and run a quiet test on request. Capture the actual callback frame counts before adding a worker or tuning a buffer. Repeat on Windows when available. Keep the first real instrument test separate from the empty device baseline.
