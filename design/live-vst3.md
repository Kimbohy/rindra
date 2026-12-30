# Live VST3 worker test

**21 December 2026 · Debian 13 x86-64 · player revision `779c838`.** Three instances of Nekobi 1.1.0 ran in separate processes. In each of three short runs the first instance kept playing while the second froze and the third exited. Panic silenced the surviving note and a new note played afterward.

## How the player handles a deadline

The [player](../src/audio/play/mod.rs) shares one [eight-slot ring](../crates/rindra-transport/src/lib.rs) with each [instrument process](../crates/rindra-worker/src/live.rs). Linux uses a size-sealed memory file through `/proc` and a futex. Windows uses a named memory mapping and an event. The device callback wakes the worker and never waits for it. The worker watches the lifetime of the host's control pipe.

Each request carries a generation, instrument number, sample position, frame count and ordered events. Only the matching interval of completed audio can be mixed. A missing interval contributes silence for that layer. A full queue, non-finite sample, invalid reply or worker exit mutes that instrument. There is no automatic restart. Each requested instance gets its own worker, including repeated use of the same bundle.

The delay is fixed in samples at the requested buffer size. Smaller callbacks can split or join returned blocks. An input that needs more than eight outstanding requests can exhaust the queue. An oversized callback stops the stream. At 48 kHz with 128 frames, the worker delay alone is 2.67 ms. MIDI collection, plugin latency, the device and drivers add their own delays.

Panic advances the generation and rejects all previous audio. The original test used default instances. Current workers restore their prepared patches on Panic. Slow reloads can still exhaust the queue. Plugin latency compensation remains open.

## Reproduce on Linux

Use a trusted copy of the default Nekobi instrument from Debian's `dpf-plugins-vst3` package. The tests used package 1.7+ds-3 extracted outside the tracked tree. No plugin is included in Rindra. Follow the [audio build instructions](../README.md#find-native-vst3-plugins) and [private PipeWire prerequisites](pipewire-baseline.md#isolated-routing-and-device-loss). Set an absolute bundle path if it differs from the example.

```sh
cargo build --locked --release --workspace --all-features
export RINDRA_TEST_SYNTH=/usr/lib/vst3/Nekobi.vst3
cargo test --locked --release -p rindra-worker -- --ignored --nocapture
./scripts/check-pipewire.sh --vst3
RINDRA_TEST_VST3_FRAMES=256 ./scripts/check-pipewire.sh --vst3
RINDRA_TEST_VST3_RATE=44100 ./scripts/check-pipewire.sh --vst3
```

The first [worker test](../crates/rindra-worker/tests/live.rs) also passed with Kars 1.1.0. It varies block lengths, sends notes, CC64 and releases, resets the generation, verifies silence and plays a fresh note. Both DPF plugins logged an assertion for controller number 130 during mapping discovery. The adapter queries this number for program changes. Neither worker exited during these tests. The checks do not establish that the instruments respond musically to sustain.

The [live test](../src/audio/play/performance.rs) runs the actual CLI with two virtual keyboards and a third ALSA input for [learning scene buttons](#learning-scene-buttons) on the [private PipeWire setup](../scripts/check-pipewire.sh). It plays a key below the first layer’s range and a soft attack outside its velocity range, then holds physical D4 above that threshold. The [configured start of −2](#per-scene-recall-settings) makes it sound C4. The other keyboard triggers two layers from physical C5 at the shared split point. Each layer has its own [transpose mode](#per-layer-transpose-and-tuning) and [velocity response](#saved-velocity-response). The two inputs also exercise [shared sustain](#shared-sustain-after-retry), [MIDI faders](#main-fader-pickup), [MIDI Learn](#learning-a-main-fader) and held notes across [scene changes](#switching-prepared-scenes). The test verifies child ownership before suspending worker 2 and killing worker 3. Only temporary test workers receive signals. The [recording check](../scripts/check-live.py) compares output levels as the voices leave, looks for gaps of at least 128 frames during the hold, and checks silence after Panic and sound from a fresh physical E4.

## Original recorded results

All three runs used the virtual stereo output at 48 kHz and 128 frames. The first layer used −18 dB and velocities 80–127. Both other layers used −24 dB. No device xruns or over-budget host renders were reported.

| Run | Device callbacks | Worst host render (ms) | Late callbacks for workers 1 / 2 / 3 | Longest near-silent run during hold (frames) |
|---|---:|---:|---|---:|
| 1 | 1,011 | 0.032 | 0 / 7 / 1 | 0 |
| 2 | 1,005 | 0.047 | 0 / 7 / 1 | 1 |
| 3 | 1,006 | 0.032 | 0 / 7 / 1 | 0 |

The host render measurement covers the mixer callback, excluding work in the plugin processes. The deliberately failed workers account for all late replies. A separate deterministic mixer test checks exact sample continuity when two layers use one keyboard. The recording cannot rule out every audible click. Physical keyboard latency, speaker playback, large sample libraries, bridged plugins, sustained stage loads and Windows execution remain unmeasured. The Windows x64 MSVC workspace passed a compile check.

## Rack and recovery tests

The updated script saves the three layers after a temporary transpose and starts another player with that rack. The recording covers the two failures described above, then a manual retry of instrument 2. The test keeps C4 held, waits for the replacement to join, checks that it stays quiet until a fresh C5, and checks Panic and the next E4. The [callback](../src/audio/play/recovery.rs) swaps a prepared endpoint after routing the current interval. A second queue carries the retired mapping back to the control thread for cleanup. A deterministic test also checks overlapping attacks and releases on one keyboard across the swap.

Three Debian runs at 48 kHz and 128 frames passed. No device xruns or over-budget host renders were reported. The first run preceded the shutdown cleanup change in `9ecc3ed`. The other two included that change.

| Run | Playback callbacks | Worst host render (ms) | Late callbacks for survivor / replacement | Longest near-silent run during hold (frames) |
|---|---:|---:|---|---:|
| 1 | 1,241 | 0.030 | 0 / 0 | 0 |
| 2 | 1,239 | 0.087 | 0 / 0 | 1 |
| 3 | 1,241 | 0.025 | 0 / 0 | 1 |

Nekobi and Kars both passed the separate worker state round trip. The Nekobi preset test changed normalized Volume from 0.75 to 0.25, imported the preset, captured its state, removed the preset file and read 0.25 from a fresh instance. The DPF controller discovery and teardown warnings remain. A separate local two-layer check opened a saved rack with Kars missing, saved another copy, restored Kars to the search path and retried it. Both instruments started from the copy saved while Kars was unavailable.

On 22 December the extended test at `3a96179` routed instrument 2 to Main only through the `upper` group. While playing Monitor, the test set that send to −18 dB, set the group to −6 dB, unmuted the group and muted Monitor. The rack reopened on Main with the saved routing. The replacement instrument rejoined through the group on a fresh note. At 48 kHz and 128 frames, the recording covered 1,242 playback callbacks with a worst host render of 0.089 ms. There were no reported xruns, over-budget renders, near-silent frames during the hold or late callbacks from the survivor or replacement.

A separate local check opened a copy of a schema 1 Nekobi and Kars rack, changed instrument 2's Monitor send to −34 dB and saved a new schema 2 file. Both patches reopened on Main. The patch hashes, instrument identities, input positions, velocity limits and Main levels matched the original. The original file stayed byte-for-byte identical.

Windows x64 passed a Rust target check with the SQLite native build bypassed on Linux. Windows native compilation, linking and playback still need a Windows machine.

## Saved keyboard splits

On 28 December 2026, the [three-worker performance](../src/audio/play/performance.rs) at `b9eb0e8` saved a schema 3 rack and opened it in a new player. The first keyboard used keys 60–64 at velocities 80–127. B3 (59) at velocity 110 and C4 (60) at velocity 50 should be silent. C4 at velocity 110 should sound until Panic, and E4 (64) should play afterward.

On the second keyboard, layer 2 used keys 72–127 and layer 3 used 0–72. C5 (72) played both layers. After the stall, exit and retry, layer 2 had to ignore the held C5 and a new B4 (71). The recording check required a level increase on the next C5.

The [simulated worker test](../src/audio/play/tests.rs) checks the actual MIDI messages at the boundaries, including keys 0 and 127. Physical C4 at velocity 79 reaches one layer. Velocity 80 reaches both. Changing global transpose while notes are down leaves their release pitches and destinations intact.

### Timing and diagnostics

The final six runs at `8d4d25f` all passed on Debian at 48 kHz. The check fails for 128 or more consecutive near-silent frames during the hold at either buffer size. The player reported zero over-budget renders, zero output xruns and zero late responses from the surviving and replacement workers in these runs.

| Frames | Playback callbacks | Worst host render (ms) | Longest near-silent run (frames) |
|---|---|---|---|
| 128 | 1,406 / 1,405 / 1,406 | 0.080 / 0.087 / 0.082 | 1 / 0 / 0 |
| 256 | 704 / 706 / 704 | 0.090 / 0.104 / 0.118 | 2 / 1 / 1 |

Two earlier 128-frame checks failed. The first recording was discarded before the error could be diagnosed. The second had two 128-frame gaps starting at frames 118,912 and 138,240. The measured levels before and after retry matched the split. PipeWire reported errors on the virtual sink, recorder and player, even though the surviving worker had no late replies and the player reported zero output xruns. The cause remains open. See also the [console timing observations](pipewire-baseline.md#monitor-only-console-return).

On failure, `--vst3` keeps available audio and logs under `target/rindra-vst3.*`. In that directory, compare `recording.log` with `player.log`, the daemon logs and `graph.log` when `pw-top` is installed. To recheck a saved performance from the repository root, pass its `live.f32` and `attack-ms` paths to the matching revision of `python3 scripts/check-live.py`. Add `44100` as the third argument for a 44.1 kHz run. The first marker measures milliseconds from the held C4 to the fresh C5 after retry. The scene test adds three times from the same origin for the departing, shared and returning notes. The recall test adds three more for the reduced level, remembered shift and restored level. A separate test that inserted a 128-frame gap into a temporary recording failed at the injected frame and preserved the diagnostic files.

## Per-layer transpose and tuning

On 28 December 2026 the [live test](../src/audio/play/performance.rs) at `97ae05f` saved a schema 4 rack during a temporary +12 shift. The new player started at zero. It held C4 on the Global layer, changed live transpose to +5 and played physical C5 on the second keyboard. The two new voices should sound seven and twelve semitones above the held note.

| Layer | Mode | Expected MIDI behavior |
|---|---|---|
| 1 | Global | The held C4 stays at 60. After Panic, a fresh E4 (64) sends A4 (69). |
| 2 | Fixed −5 | Physical C5 sends G4 (67). After retry, the next physical C5 restores G4. |
| 3 | Off | Physical C5 sends C5 (72) until the worker exits. |

The [recording check](../scripts/check-live.py) measures the first note and tests the fifth and octave relative to it in 180 ms Hann windows. It checks the disappearance and return of the expected intervals through worker loss and retry, and looks for 440 Hz after Panic. Separate [simulated worker tests](../src/audio/play/tests.rs) check the exact MIDI messages, releases and omission of pitches outside 0–127.

All four recordings passed the interval and recovery checks. The 44.1 kHz runs also passed the initial tuning check. The default 48 kHz runs printed a tuning warning. `RINDRA_TEST_VST3_RATE` changes only the private test daemon and recorder.

| Rate (Hz) | Frames | Initial C4 (Hz) | Worst render (ms) | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 261 | 0.191 | 1 / 1 |
| 44,100 | 256 | 261 | 0.092 | 0 / 0 |
| 48,000 | 128 | 285 | 0.085 | 0 / 0 |
| 48,000 | 256 | 285 | 0.094 | 0 / 0 |

The initial 285 Hz also occurred in a recording made before per-layer transpose. The following investigation identified the cause and verified a workaround.

### Nekobi sample rate setup

On 29 December 2026 an offline render through `vst3-host` 0.12.0 reproduced the fault without the player, MIDI devices or PipeWire. At 48 kHz the first instance played MIDI note 69 at 478.72 Hz. A second instance opened while the first remained loaded played 439.87 Hz. Switching the next instance to 44.1 kHz produced 404.11 Hz. The pitch followed the previous sample rate.

[Nekobi 1.1.0](https://github.com/DISTRHO/DPF-Plugins/blob/v1.7/plugins/Nekobi/DistrhoPluginNekobi.cpp#L86-L94) sets the oscillator time step in its constructor. Its synth never updates that value on a [sample rate change](https://distrho.github.io/DPF/classPlugin.html). In the [Debian source archive](https://deb.debian.org/debian/pool/main/d/dpf-plugins/dpf-plugins_1.7+ds.orig.tar.xz), `dpf/distrho/src/DistrhoPluginVST3.cpp` starts the first instance at 44.1 kHz. Later, `setup_processing` saves the host rate for the next instance. Playing a 44.1 kHz oscillator at 48 kHz explains the shift from 261.63 Hz to about 285 Hz.

Since `34cea2c` the [worker and probe](../crates/rindra-worker/src/plugin.rs) configure a temporary instance at the requested rate and keep it alive until the playing instance exists. Only the playing instance receives the patch, state and MIDI. The worker skips this extra load at 44.1 kHz and limits it to the Linux Nekobi 1.1.0 class. It runs on startup, retry and Panic. Skipping it on Panic produced 479 Hz again because module teardown clears the cached setup. The worker leaves MIDI pitches and saved tuning untouched.

Three consecutive offline loads at 48 kHz each produced 261.61 Hz for C4 and 439.87 Hz for A4. The [recording check](../scripts/check-live.py) now requires both notes within 2 Hz of target. It rejected the old 285 Hz recording and a separate recording with 479 Hz after Panic.

| Rate (Hz) | Frames | C4 on reopen (Hz) | A4 after Panic (Hz) | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 261 | 440 | 0 / 0 |
| 44,100 | 256 | 261 | 440 | 0 / 0 |
| 48,000 | 128 | 261 | 440 | 1 / 1 |
| 48,000 | 256 | 261 | 440 | 0 / 1 |

All four private PipeWire recordings passed, including the fifth on retry, pedal and Pickup checks. Repeat runs at 48 kHz also passed, with 1 / 1 late callbacks at 128 frames and 0 / 0 at 256. All six runs reported zero output xruns. The longest near-silent stretch in the held note was five frames. The tests cover virtual MIDI on Debian.

## Saved velocity response

On 28 December 2026 the [three-worker performance](../src/audio/play/performance.rs) at `0c22baf` saved a schema 5 rack. It checked the restored velocity mappings and opened the file in a new player.

| Layer | Response | Physical strike and expected MIDI velocity |
|---|---|---|
| 1 | Linear, range 80–127, gradual to 110 | C4 at 50 is silent. C4 at 110 sends 110. After Panic, E4 at 90 sends 37. |
| 2 | Fixed 110 | C5 at 118 sends 110. After retry, a fresh C5 at 1 also sends 110. |
| 3 | Hard | The same C5 at 118 sends 110 before this worker exits. |

The [simulated workers](../src/audio/play/tests.rs) check exact MIDI messages for the [piano and strings example](first-playable.md#the-first-layered-rack), including overlapping presses of C4 with different velocities. The [recovery test](../src/audio/play/recovery.rs) checks the 90 and 37 attacks before and after retry with a held pedal. The replacement receives the pedal state and waits for a fresh note.

The [recording check](../scripts/check-live.py) tests audible entry, intervals, continuity, retry and Panic. Audio level alone cannot identify a MIDI velocity. All four private PipeWire recordings passed, with at most one consecutive silent frame during the hold and zero reported output xruns. The [initial tuning warning](#per-layer-transpose-and-tuning) recurred at 48 kHz.

| Rate (Hz) | Frames | Initial C4 (Hz) | Worst render (ms) | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 261 | 0.188 | 1 / 1 |
| 44,100 | 256 | 261 | 0.105 | 0 / 0 |
| 48,000 | 128 | 285 | 0.078 | 1 / 0 |
| 48,000 | 256 | 285 | 0.170 | 0 / 0 |

## Shared sustain after retry

On 28 December 2026 the [live test](../src/audio/play/performance.rs) at `ebe197c` saved and reopened a schema 6 rack. Layer 1 followed its own pedal. Layer 2 played notes from input 2 and took sustain from input 1 with Next press. Layer 3 ignored sustain. Input 1 held the pedal through a stall and replacement of layer 2. The test sent another down value before a fresh attack and Panic.

After Panic, the test played the same physical C5 on input 2 three times, each for 150 ms. The [recording check](../scripts/check-live.py) measured sound after releasing the key with input 2's pedal down, then with input 1's pedal down, then on a new strike after lifting input 1's pedal. Only the shared pedal sustained the note. The original sustained sound could continue to decay after pedal-up. The final measurement checks the release of a fresh note.

| Rate (Hz) | Frames | Own pedal peak | Shared pedal peak | Fresh note after lift, release peak | Worst render (ms) |
|---:|---:|---:|---:|---:|---:|
| 44,100 | 128 | 0 | 0.00366 | 0 | 0.091 |
| 44,100 | 256 | 0 | 0.00366 | 0 | 0.195 |
| 48,000 | 128 | 0 | 0.00362 | 0 | 0.073 |
| 48,000 | 256 | 0 | 0.00362 | 0 | 0.114 |

All four private PipeWire runs passed with zero reported output xruns and zero late callbacks on the survivor and replacement. These runs predated the [48 kHz tuning fix](#nekobi-sample-rate-setup). The [simulated recovery test](../src/audio/play/recovery.rs) checks the exact CC64 sequence for Immediate and Next press, including values 63 and 64. The [routing tests](../src/audio/play/tests.rs) cover separate channels, ignored pedals and disconnecting a shared pedal while a key on another input remains down. Real keyboards and other patches still need testing.

## Main fader Pickup

On 29 December 2026 the [live test](../src/audio/play/performance.rs) at `384e3c0` saved a schema 7 rack. Layer 1 used input 1 for notes and input 2, channel 1, CC 21 for its Main fader. The saved level was −18 dB and the endpoints were −30 and −6 dB. After reopening, worker loss, retry and the pedal sequence, the player repeated the same physical E4 five times.

A sweep on input 1 left this assignment alone. Input 2 started at 106. Moving to 40 crossed the marker at 64. The next two moves reached 0 and 127. A console edit restored −18 dB before the last move to 110. The [recording check](../scripts/check-live.py) compares each peak with the first attack and allows 5% deviation from the expected amplitude ratio.

| Rate (Hz) | Frames | Cross marker | Low end | High end | After manual edit |
|---:|---:|---:|---:|---:|---:|
| Expected | | 1.0000 | 0.2512 | 3.9811 | 1.0000 |
| 44,100 | 128 | 1.0001 | 0.2512 | 3.9814 | 1.0014 |
| 44,100 | 256 | 1.0001 | 0.2512 | 3.9823 | 1.0011 |
| 48,000 | 128 | 1.0000 | 0.2513 | 3.9822 | 1.0015 |
| 48,000 | 256 | 1.0000 | 0.2512 | 3.9819 | 1.0012 |

All four private PipeWire runs passed. These runs predated the [48 kHz tuning fix](#nekobi-sample-rate-setup). The [four-channel simulation](../src/audio/play/tests/faders.rs) separately checks every Monitor sample while linked targets pick up at different positions on Main. These tests use virtual MIDI. Physical fader travel and response time remain unmeasured.

After the endpoint correction in `bc12895`, the 44.1 kHz / 128-frame and 48 kHz / 256-frame checks passed again. [Core tests](../crates/rindra-core/tests/controls.rs) cover two additional cases. Reaching a fractional dB endpoint keeps its exact value for recall. If the first movement across a marker lands at the very end of travel, returning to that point keeps the contact level until the opposite end is reached.

## Learning a Main fader

On 30 December 2026 the [performance test](../src/audio/play/performance.rs) at `234f9fb` used [MIDI Learn](../README.md#learn-a-main-fader) to assign input 2, channel 1, CC 21 to layer 1. It checked the existing assignment shown when learning the same control for layer 3. It saved during that preview. Only layer 1 had a mapping on reopen.

After the [Pickup sequence](#main-fader-pickup), layer 1 was at −18 dB with the controller at 110. During Learn for layer 3 the test sent 64, 0 and 127 on the same control. This sweep would normally bring layer 1 to −6 dB. The test repeated the same E4 during review, after cancelling and moving to 100, then after reaching 64 and lowering the fader to 0. The [recording check](../scripts/check-live.py) compares each attack with the original −18 dB reference and allows a 5% deviation.

| Rate (Hz) | Frames | During preview | After cancel | After Pickup | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|---:|
| Expected | | 1.0000 | 1.0000 | 0.2512 | |
| 44,100 | 128 | 1.0036 | 1.0041 | 0.2524 | 0 / 0 |
| 44,100 | 256 | 1.0038 | 1.0048 | 0.2524 | 0 / 0 |
| 48,000 | 128 | 1.0017 | 1.0024 | 0.2518 | 1 / 1 |
| 48,000 | 256 | 1.0030 | 1.0041 | 0.2524 | 0 / 0 |

All four Debian recordings passed with zero reported output xruns. The longest near-silent stretch during the held C4 was two frames. These measurements use virtual ALSA inputs, private PipeWire outputs and Nekobi 1.1.0. Physical fader response remains unmeasured.

After the cancellation fix in `b50fe04`, the same checks passed at 48 kHz with 128 frames and at 44.1 kHz with 256 frames. The [regression test](../src/audio/play/tests/learn.rs) exercises an earlier cancellation than the recorded sequence. A queued 0 followed by a captured 127 and immediate cancellation used to move Main from −18 to −19.2 dB on the way down to 80. The player now holds −18 dB until the fader reaches its marker at 32.

## Switching prepared scenes

On 30 December 2026 the [live test](../src/audio/play/performance.rs) at `c95404f` saved a [schema 8 rack](project-storage.md#implemented-rack-snapshots) with four scenes and reopened it in a new player. After the failure and recovery sequence, instruments 1 and 2 were running and 3 remained offline.

1. Scene 1 included all three instruments. Physical C4 on input 1 sounded F4 with transpose +5. Switching to scene 2 selected instruments 2 and 3, reported 3 as unavailable and cancelled pending Learn. F4 continued on instrument 1 until release. A fresh C4 on the same input was silent.
2. Physical C5 on input 2 sounded G4 through instrument 2's fixed −5 shift and the upper group. The note continued through a switch to scene 3, which shared instrument 2 and brought back instrument 1.
3. Scene 4 contained only the offline instrument. The next `scenes` listing showed scene 3 still selected. A fresh physical C4 sounded at concert pitch after the successful switches reset temporary transpose.

The [recording check](../scripts/check-live.py) measures the F4 and G4 components in 180 ms windows on either side of each switch. It rejects a missing voice or a gap of 128 or more consecutive near-silent frames across a switch. The four consecutive Debian runs below passed with virtual ALSA keyboards, private PipeWire outputs, Nekobi 1.1.0 and zero reported output xruns.

| Rate (Hz) | Frames | F4 before / after | G4 before / after | Fresh C4 (Hz) | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|---:|
| 44,100 | 128 | 0.01100 / 0.00988 | 0.00548 / 0.00491 | 261 | 0 / 0 |
| 44,100 | 256 | 0.01100 / 0.00988 | 0.00548 / 0.00491 | 261 | 0 / 0 |
| 48,000 | 128 | 0.01100 / 0.00980 | 0.00548 / 0.00488 | 261 | 1 / 1 |
| 48,000 | 256 | 0.01100 / 0.00980 | 0.00548 / 0.00488 | 261 | 0 / 0 |

An earlier 48 kHz / 128-frame trial failed the original C4 continuity check. The recording contained 128 silent frames starting at frame 540,032, about 1.23 seconds after onset. A second 128-frame gap occurred at frame 747,264. The scene sequence began 9.34 seconds after onset and passed its individual checks. The graph recorded eight errors on the player and two on the recorder. The player reported zero output xruns and one late callback each on the surviving and replacement workers. The cause remains open. See [timing and diagnostics](#timing-and-diagnostics).

## Per-scene recall settings

On 30 December 2026 the [live test](../src/audio/play/performance.rs) at `9b664f4` opened a new player with the saved [schema 9 rack](project-storage.md#implemented-rack-snapshots). Scene 1 followed the rack's starting transpose of −2 with live transpose recall on. The original player saved at +12. In all four recordings the new player sounded C4 near 261 Hz from physical D4.

After the [scene changes](#switching-prepared-scenes), scene 3 used its own starting transpose of zero with both recall options off. The test played C4 at the saved −18 dB, lowered Main to −30 dB and repeated the note. It then set live transpose to +7 and switched to scene 1. Physical C4 sounded F4 near 349 Hz, recalling the earlier +5. Returning to scene 3 brought back C4 near 261 Hz and the saved Main level.

The [recording check](../scripts/check-live.py) compares the C4 amplitude at 261.63 Hz with the reference in scene 3. Each window lasts 180 ms and starts 60 ms after the attack. The allowed relative error is 5%.

| Rate (Hz) | Frames | After −12 dB edit | On return | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| Expected | | 0.2512 | 1.0000 | |
| 44,100 | 128 | 0.2512 | 0.9997 | 0 / 0 |
| 44,100 | 256 | 0.2512 | 0.9998 | 0 / 0 |
| 48,000 | 128 | 0.2512 | 1.0003 | 1 / 1 |
| 48,000 | 256 | 0.2512 | 1.0000 | 0 / 0 |

All four Debian runs passed with Nekobi 1.1.0, virtual ALSA inputs and a private PipeWire output. The longest near-silent stretch in the initial hold was one frame. The player reported zero output xruns. The earlier [128-frame gaps](#switching-prepared-scenes) remain unexplained. Physical hardware is still untested.

## MIDI scene buttons

On 30 December 2026 the [live test](../src/audio/play/performance.rs) at `8a6dd04` saved a [schema 10 rack](project-storage.md#implemented-rack-snapshots) with a third virtual ALSA input dedicated to [scene selection](../README.md#switch-scenes-with-midi-buttons). A new player opened the rack with all three input IDs and no button options. All buttons used channel 16.

- During Main fader Learn, CC 80 sent 64 then 127 under a held F4. Learn cancelled and scene 2 stayed selected through the second down value. A new C4 attack was silent there. Sending 63, 127 and 0 on CC 80 under a held G4 selected scene 3. The [continuity check](#switching-prepared-scenes) passed across both changes.
- The console's request for offline scene 4 kept scene 3 active. After a −12 dB edit and a live transpose change, two quick CC 81 presses selected scene 2 at −2 then scene 1 at +5. Physical C4 sounded F4 near 349 Hz.
- CC 82 selected scene 3 directly. Physical C4 sounded near 261 Hz at its saved level. The ratios below use the same [reference and measurement windows](#per-scene-recall-settings) as the console test.

| Rate (Hz) | Frames | After −12 dB edit | Direct return | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 0.2512 | 0.9997 | 0 / 0 |
| 44,100 | 256 | 0.2511 | 0.9997 | 0 / 0 |
| 48,000 | 128 | 0.2511 | 0.9998 | 1 / 1 |
| 48,000 | 256 | 0.2512 | 1.0000 | 0 / 0 |

All four private PipeWire runs passed on Debian with Nekobi 1.1.0. The longest near-silent stretch during the initial hold was two frames. The player reported zero output xruns. Controller loss and queued presses have [simulated coverage](../src/audio/play/tests/buttons.rs). Physical foot controllers and their latency remain untested.

## Learning scene buttons

On 30 December 2026 the [live test](../src/audio/play/performance.rs) at `b86f3ea` opened the third virtual MIDI input as a spare with `--controller 3`. In scene 1 it [learned](../README.md#learn-a-scene-button) Next on CC 80, Previous on CC 81 and a jump to scene 2 on CC 82. Learning scene 3 on CC 82 showed the existing scene 2 assignment before `learn replace`. The test sent 64 to capture each press, 127 while still down after confirmation and finally 0 to release. Scene 1 stayed selected.

The first player saved all three confirmed assignments while a separate Main fader proposal was pending. A second player reopened the schema 10 rack using the three input IDs alone for MIDI. It repeated the [held and shared note checks](#midi-scene-buttons), including two quick Previous presses and the direct return to scene 3. In each recording, physical C4 sounded near 349 Hz on return to scene 1 and near 261 Hz after CC 82 selected scene 3.

| Rate (Hz) | Frames | After −12 dB edit | Direct return | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 0.2511 | 0.9999 | 1 / 0 |
| 44,100 | 256 | 0.2512 | 1.0001 | 0 / 0 |
| 48,000 | 128 | 0.2512 | 0.9999 | 1 / 1 |
| 48,000 | 256 | 0.2512 | 1.0000 | 0 / 0 |

All four recordings passed with Nekobi 1.1.0 and private PipeWire output on Debian. The longest near-silent stretch during the initial hold was two frames. The player reported zero output xruns. Physical pedals remain untested.

## MIDI Panic button

On 30 December 2026 the [live test](../src/audio/play/performance.rs) at `3ee4855` learned [Panic](../README.md#assign-a-panic-button) on the third virtual MIDI input, channel 16, CC 83 alongside the three scene buttons. It confirmed while held, released and saved a [schema 11 rack](project-storage.md#implemented-rack-snapshots). A new player reopened it using the three MIDI IDs with no assignment options.

With one surviving worker, one replacement and one offline instrument, the test sent 127 on CC 83 while notes and sustain were down. The [recording check](../scripts/check-live.py) required exact silence in the 160 ms window starting 70 ms after the scheduled press. The test played E4 300 ms after the press and sent 64 on the same button 50 ms into the new note. The live transpose of +5 still applied and A4 continued through that repeated down message.

| Rate (Hz) | Frames | A4 after Panic (Hz) | Longest quiet stretch in initial hold (frames) | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | 440 | 0 | 0 / 0 |
| 44,100 | 256 | 440 | 0 | 0 / 0 |
| 48,000 | 128 | 440 | 3 | 1 / 1 |
| 48,000 | 256 | 440 | 1 | 0 / 0 |

All four private PipeWire recordings passed with Nekobi 1.1.0 on Debian. The player reported zero output xruns. The measurement windows are relative to recorded notes and test markers. Physical button latency remains unmeasured.

## Meter readings during worker recovery

On 30 December 2026, the [live test](../src/audio/play/performance.rs) at `a710cdf` checked [meters](../README.md#find-a-silent-signal) with three Nekobi 1.1.0 workers on Debian. The test stalled instrument 2 and killed instrument 3. After 350 ms, both read `offline` while instrument 1 continued playing C4. A second snapshot 250 ms after instrument 2 rejoined showed it as `silent` before any new note. Instrument 3 remained offline.

Each pair of values below shows the peak of instrument 1 followed by Main, in dBFS. Left and right matched. The saved send lowered Main by 18 dB throughout.

| Rate (Hz) | Frames | After failure, instrument 1 → Main | After retry, instrument 1 → Main | Late callbacks on survivor / replacement |
|---:|---:|---:|---:|---:|
| 44,100 | 128 | −25.5 → −43.5 | −26.4 → −44.4 | 0 / 1 |
| 44,100 | 256 | −25.5 → −43.5 | −26.4 → −44.4 | 0 / 0 |
| 48,000 | 128 | −25.8 → −43.8 | −26.9 → −44.9 | 1 / 1 |
| 48,000 | 256 | −25.8 → −43.8 | −26.8 → −44.8 | 0 / 0 |

All four private PipeWire recordings passed the [audio checks](../scripts/check-live.py), including A4 after Panic. The longest near-silent stretch during the initial hold was one frame in each recording. The player reported zero over-budget renders and zero output xruns. The [sine test](pipewire-baseline.md#live-meter-readings) separately compares the displayed output levels with recorded samples.
