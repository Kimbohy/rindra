# Live VST3 worker test

**21 December 2026 · Debian 13 x86-64 · player revision `394dd9b`.** Three instances of Nekobi 1.1.0 ran in separate processes. In each of three short runs the first instance kept playing while the second froze and the third exited. Panic silenced the surviving note and a new note played afterward.

## How the player handles a deadline

The [player](../src/audio/play/mod.rs) shares one [eight-slot ring](../crates/rindra-transport/src/lib.rs) with each [instrument process](../crates/rindra-worker/src/live.rs). Linux uses a size-sealed memory file through `/proc` and a futex. Windows uses a named memory mapping and an event. The device callback wakes the worker and never waits for it. The worker watches the lifetime of the host's control pipe.

Each request carries a generation, instrument number, sample position, frame count and ordered events. Only the matching interval of completed audio can be mixed. A missing interval contributes silence for that layer. A full queue, non-finite sample, invalid reply or worker exit mutes that instrument. There is no automatic restart. Each requested instance gets its own worker, including repeated use of the same bundle.

The delay is fixed in samples at the requested buffer size. Smaller callbacks can split or join returned blocks. An input that needs more than eight outstanding requests can exhaust the queue. An oversized callback stops the stream. At 48 kHz with 128 frames, the worker delay alone is 2.67 ms. MIDI collection, plugin latency, the device and drivers add their own delays.

Panic advances the generation and rejects all previous audio. The worker replaces its instrument with a fresh default instance before accepting new notes. This can lose unsaved edits and a slow reload can exhaust the queue. Plugin state restoration, live retries and compensation for different plugin latencies remain open.

## Reproduce on Linux

Use a trusted copy of the default Nekobi instrument from Debian's `dpf-plugins-vst3` package. The tests used package 1.7+ds-3 extracted outside the tracked tree. No plugin is included in Rindra. Follow the [audio build instructions](../README.md#find-native-vst3-plugins) and [private PipeWire prerequisites](pipewire-baseline.md#isolated-routing-and-device-loss). Set an absolute bundle path if it differs from the example.

```sh
cargo build --locked --release --workspace --all-features
export RINDRA_TEST_SYNTH=/usr/lib/vst3/Nekobi.vst3
cargo test --locked --release -p rindra-worker --test live -- --ignored
./scripts/check-pipewire.sh --vst3
```

The first [worker test](../crates/rindra-worker/tests/live.rs) also passed with Kars 1.1.0. It varies block lengths, sends notes, CC64 and releases, resets the generation, verifies silence and plays a fresh note. Both DPF plugins logged an assertion for controller number 130 during mapping discovery. The adapter queries this number for program changes. Neither worker exited during these tests. The checks do not establish that the instruments respond musically to sustain.

The [live test](../src/audio/play/performance.rs) runs the actual CLI and two ALSA sources on the [private PipeWire setup](../scripts/check-pipewire.sh). It sends a soft attack outside the first layer's velocity range, then holds C4 above that threshold. The other keyboard layers two C5 voices. The test verifies child ownership before suspending worker 2 and killing worker 3. Only temporary test workers receive signals. The [recording check](../scripts/check-live.py) compares output levels as the voices leave, looks for gaps of at least 128 frames during the hold, and checks silence after Panic and sound from a fresh E4.

## Recorded results

All three runs used the virtual stereo output at 48 kHz and 128 frames. The first layer used −18 dB and velocities 80–127. Both other layers used −24 dB. No device xruns or over-budget host renders were reported.

| Run | Device callbacks | Worst host render (ms) | Late callbacks for workers 1 / 2 / 3 | Longest near-silent run during hold (frames) |
|---|---:|---:|---|---:|
| 1 | 1,011 | 0.032 | 0 / 7 / 1 | 0 |
| 2 | 1,005 | 0.047 | 0 / 7 / 1 | 1 |
| 3 | 1,006 | 0.032 | 0 / 7 / 1 | 0 |

The host render measurement covers the mixer callback, excluding work in the plugin processes. The deliberately failed workers account for all late replies. A separate deterministic mixer test checks exact sample continuity when two layers use one keyboard. The recording cannot rule out every audible click. Physical keyboard latency, speaker playback, large sample libraries, bridged plugins, sustained stage loads and Windows execution remain unmeasured. The Windows x64 MSVC workspace passed a compile check.
