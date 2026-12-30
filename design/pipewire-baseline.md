# First PipeWire output check

On 21 December 2026, Rindra completed 12 short silent runs on the laptop's analog stereo output. Every fixed buffer request matched the observed callback size. CPAL reported zero xruns and the silence generator never exceeded one block period.

## Device and method

- Release build at `f373d38`, Rust 1.100.1, CPAL 0.18.2 with the `audio` feature enabled in Rindra.
- AMD Ryzen 5 PRO 5650U, performance governor, Debian 13 x86-64, kernel 6.12.121+deb13-amd64.
- PipeWire 1.4.2, Ryzen HD Audio Controller Analog Stereo, 48,000 Hz stereo f32.
- One two-second warm-up followed by three two-second trials per setting, in table order. No instruments, effects, MIDI or UI. No system-wide quantum changes.

| Requested frames | Observed frames per callback | Callbacks in trials 1 / 2 / 3 | Worst render per trial (ms) |
|---|---:|---|---|
| Default | 1,024 | 94 / 94 / 94 | 0.002 / 0.001 / 0.001 |
| 128 | 128 | 751 / 750 / 750 | 0.001 / 0.001 / 0.002 |
| 256 | 256 | 375 / 375 / 375 | 0.001 / 0.001 / 0.002 |
| 64 | 64 | 1,501 / 1,503 / 1,501 | 0.001 / 0.001 / 0.001 |

The control thread checks progress every 5 ms, so a trial can include a few extra callbacks. Render time measures only the work of generating the signal. Physical latency, audible glitches, speaker routing and stability with loaded instruments remain unmeasured. The results are insufficient to recommend 64 frames for performance.

To repeat, follow the [native audio build instructions](../README.md#native-audio-preview), select the analog output ID from `rindra outputs` and run `rindra check 'OUTPUT_ID'` four times per setting. Omit `--frames` for the default and add `--frames 128`, `--frames 256` or `--frames 64` for each fixed size. Keep `--tone` off for this comparison.

## Isolated routing and device loss

Run [the integration test](../scripts/check-pipewire.sh) from the workspace root after building the release audio binary. It uses Bash, GNU timeout, dbus-run-session, Python 3, PipeWire and its command-line tools, and WirePlumber with the policy profile (tested on 0.5.8).

```sh
./scripts/check-pipewire.sh
```

The script starts a private PipeWire server with a virtual stereo output and records its monitor. Both checks passed with the script at `e3a6181`.

1. At 48 kHz the recorded left and right bursts each lasted about 400 ms, peaked at 0.01 full scale and started 750 ms apart. Only the virtual output received the tone.
2. Removing the selected output during a silent check stopped callbacks. Rindra detected the stall and returned an error. Opening the missing ID again failed even with a spare output available.

The Windows x64 MSVC target passed `cargo check` with WASAPI enabled. Linking, playback and device loss on Windows 11 remain pending. Record follow-up measurements on the [test sheet](test-run.md).

## MIDI to audio on two virtual keyboards

On 21 December 2026, three short runs of the release player at `aa8d697` passed on the same Debian machine. Each used two temporary ALSA sequencer sources, midir 0.11.2, the Rindra engine, two built-in sine instruments and the private PipeWire output at 48 kHz stereo f32. No physical keyboard or speakers participated.

To repeat with the ALSA sequencer available and the [native build dependencies](build-and-release.md#native-setup-when-needed) installed, run the following from the project root.

```sh
cargo build --locked --release --features audio,midi
./scripts/check-pipewire.sh --play
```

The [performance test](../src/audio/play/tests.rs) starts the actual CLI. Input 1 holds A4 with CC64 after key release. Input 2 adds A5 on channel 16. Removing input 1 leaves only A5. Panic silences the remaining sound. Transposing by 12 semitones makes the next softer A4 on input 2 sound as A5. A zero-velocity Note On releases it.

The [recording check](../scripts/check-keyboard.py) examines 440 Hz and 880 Hz over 25 ms windows and requires the successive states to persist for at least 125 ms. It checks both channels, the quieter velocity and silence after Panic and release. Separate in-memory tests cover the same note on the same channel from different keyboards, queue overflow and sample offsets.

| Trial | Frames requested and observed | Callbacks | Worst render (ms) | Over budget | Reported xruns |
|---|---:|---:|---:|---:|---:|
| 1 | 128 | 914 | 0.019 | 0 | 0 |
| 2 | 128 | 914 | 0.026 | 0 | 0 |
| 3 | 128 | 912 | 0.036 | 0 | 0 |

On 22 December the extended test at `3a96179` selected a custom monitor named `phones` and attenuated Main by 20 dB. After the unplug, lowering the monitor send by 20 dB reduced the held A5 to one tenth of its amplitude. Muting the monitor master produced silence. Restoring the send and unmuting brought A5 back before Panic. At 48 kHz and 128 frames, the run recorded 1,250 callbacks, a worst render of 0.082 ms, zero over-budget renders and zero reported xruns.

The render measurement includes event collection, routing, synthesis, mixing and output conversion. The test does not measure physical key-to-sound latency, time to detect a device change, or performance with external plugins. A physical keyboard, sustain pedal and Windows 11 run remain pending.

## Live meter readings

On 30 December 2026, three runs of `./scripts/check-pipewire.sh --play` at `a710cdf` checked [live meters](../README.md#find-a-silent-signal) on Debian. Two virtual MIDI keyboards played the built-in sine instruments at 48 kHz and 128 frames. The player routed the `phones` monitor to pair 1 and reported Main as unassigned.

The [recording check](../scripts/check-keyboard.py) verifies that the recorded channels are equal and identifies A4 and A5 in 25 ms windows. For each state lasting at least five windows, it measures the peak in the middle window, away from note changes and gain ramps. Both displayed channels matched their recording to the displayed precision of 0.1 dB in all 24 snapshots. The peak of the overlapping notes varies with their relative phase.

| State | Peak per channel on phones (dBFS) |
|---|---:|
| Pedal holds A4 after key release | −32.0 |
| A4 and A5 overlap | −27.0 in run 1, −26.0 in runs 2 and 3 |
| A5 continues after keyboard 1 disconnects | −32.0 |
| Lower the send by 20 dB while instrument 2 stays at −32.0 dBFS | −52.0 |
| Mute the monitor master | `muted · silent` |
| Restore the send and unmute | −32.0 |
| Panic | `silent` |
| Play A4 at velocity 64 with live transpose +12 | −38.0 |

The worst render in each run took 0.119, 0.052 and 0.131 ms respectively. The player reported zero over-budget renders and zero output xruns. In a separate four-channel `--pairs` run, muting Main left Monitor playing at −32.0 dBFS. The test also checked the reverse and swapped the pairs on restart. See the [VST3 worker readings](live-vst3.md#meter-readings-during-worker-recovery) for the offline and retry cases.

## Read-only MCP during playback

At `c9a3b13` on 30 December 2026, the [private test](../scripts/check-pipewire.sh) compared the same two-keyboard performance with sharing off (`--play`) and on (`--mcp`). Each run used a 48 kHz stereo sink and 128 frames on Debian.

The [test client](../src/audio/play/tests/inspection.rs) initialized the release MCP adapter over stdio, listed its single tool and checked that a Panic tool and a `quit` argument were rejected. With A4 sustained after key release, the client's `rindra_status` result matched the player's `status` for the version, mixer, scenes, instruments and outputs. The test killed the adapter during the hold. Playback continued through A5, keyboard loss and a send change.

A fresh adapter observed the disconnected instrument and muted monitor. After `inspect off` its next request failed without returning the previous reading. Closing the adapter's standard input left the player available for unmute, Panic and a new transposed note.

| Run | Worst player render (ms) | Over budget | Reported output xruns | Stereo readings matching the recording |
|---|---:|---:|---:|---:|
| Sharing off | 0.056 | 0 | 0 | 8 / 8 |
| Sharing on, run 1 | 0.057 | 0 | 0 | 8 / 8 |
| Sharing on, run 2 | 0.050 | 0 | 0 | 8 / 8 |
| Sharing on, run 3 | 0.128 | 0 | 0 | 8 / 8 |

An earlier test caught extra decimal digits when the adapter widened a peak from 32 to 64 bits. The [adapter tests](../crates/rindra-mcp/src/server.rs) now check that the same JSON decimal survives the round trip. Each run above passed the [recorded peak comparison](#live-meter-readings). This validates the local connection with a test client. Physical latency, stage loads and third-party assistants remain untested.

## Independent stereo pairs

On 22 December 2026, the [release player](../src/audio/play/mod.rs) at `846c18c` used two stereo pairs on one four-channel virtual device. Run the [private test](../scripts/check-pipewire.sh) with the same prerequisites as the keyboard test above.

```sh
cargo build --locked --release --workspace --all-features
./scripts/check-pipewire.sh --pairs
```

1. The script creates a private sink with `audio.channels=4` and positions FL, FR, RL and RR. The test tone plays on pair 2 only. The recording checks channel order, burst length and silence on pair 1. The player rejects pair 3 before opening MIDI.
2. Two virtual keyboards hold A4 on Main and A5 on Monitor. [The player test](../src/audio/play/tests.rs) mutes and unmutes each master independently. Both sinks are recorded with remixing disabled on the recorders. [The recording check](../scripts/check-pairs.py) compares left and right samples within each pair and checks the two pitches and mute sequence in 25 ms windows.
3. The script removes the selected sink during the chord. The player must stop even with the spare available. A new player explicitly selects the spare, assigns Main to 3–4 and Monitor to 1–2 and repeats the performance. Opening the missing ID must still fail.

The final four runs at 48 kHz observed 128 frames per callback, zero over-budget renders and zero reported xruns. Each row covers two successive launches.

| Run | First device callbacks | Worst render (ms) | Reassigned device callbacks | Worst render (ms) |
|---|---:|---:|---:|---:|
| 1 | 671 | 0.024 | 669 | 0.018 |
| 2 | 672 | 0.035 | 668 | 0.017 |
| 3 | 670 | 0.033 | 666 | 0.016 |
| 4 | 668 | 0.016 | 664 | 0.021 |

One earlier run reported unequal left and right sine samples within a pair. The original temporary recording was gone before the affected frame could be identified. The exact comparison passed in 21 subsequent playback and removal trials, including the four above. A separate 100-trial check with `pw-play` also found no mismatch. The cause remains open. For unequal channels the script now reports the file, pair, count and frame range. If the recording check fails, the script saves both four-channel f32 files and the PipeWire and WirePlumber logs under `target/rindra-pairs.*`.

The device list uses the channel count reported by CPAL. On this machine a virtual sink with four positions and no explicit `audio.channels` property appeared as stereo. Check the active device profile and verify the sockets with a quiet tone. Physical output wiring, simultaneous devices with separate clocks and Windows playback remain unverified.

### Additional output-pair checks on 28 December

During the per-layer transpose work, two 128-frame runs reported an unexpected pitch in a 25 ms analysis window. The first recording had abrupt jumps and a 128-frame gap. The second had a 256-frame gap. Fitting a combination of 440 and 880 Hz to each 128-frame block in the flagged windows gave an unwanted component below 0.000002 peak amplitude. The jumps and silence can spread energy across frequencies in the longer windows. These recordings show discontinuities. The cause is still open. The final run passed with the original thresholds. The failed recordings remain under `target/rindra-pairs.*` on the test machine.

## Monitor-only console return

On 28 December 2026 the [performance test](../src/audio/play/capture/performance.rs) at `8fdf495` used a virtual four-channel console, a spare source, a MIDI keyboard and a four-channel sink on the same private PipeWire server. It requires `pw-play` in addition to the keyboard test prerequisites. No physical input or output is needed.

```sh
cargo build --locked --release --workspace --all-features
./scripts/check-pipewire.sh --return
RINDRA_TEST_RETURN_FRAMES=128 ./scripts/check-pipewire.sh --return
```

1. The keyboard plays A4 on both Main (1–2) and Monitor (3–4). The console sends 1,200 Hz left and 1,600 Hz right on its second pair to Monitor at −6.0206 dB. Both the unused input pair and the spare source carry 3,600 Hz.
2. The test mutes and restores the return send. Panic leaves only the console. During another held A4, removing the source leaves only the keyboard. The player reports the input offline.
3. A new source with the original ID plays 1,800 and 2,200 Hz. It must stay silent through Panic and a fresh A4 until `retry return`. The new tones then join the held note. Panic leaves those tones and muting the Monitor master silences them.
4. The [recording check](../scripts/check-return.py) compares the Main channels and checks every sample against the sine instrument, including its attack, to a tolerance of 0.000001. It subtracts Main from Monitor and measures the stereo tones in 25 ms windows. Each expected state must last at least 125 ms. The check also rejects the 3,600 Hz signal above 0.001 peak amplitude.

All four default test runs at 48 kHz and 256 frames passed. The player observed 906, 901, 903 and 905 callbacks. The worst renders were 0.044, 0.126, 0.059 and 0.072 ms respectively. It reported zero over-budget renders and zero output xruns. The sampled input counters showed zero resets and zero xruns. The 256-frame setting applies to this test only.

**Open timing issue at 128 frames.** The final five trials passed. In two earlier recordings, Main skipped ahead by 128 frames and the next block was silent on all four channels. One gap occurred before source removal and one after it. The player reported zero output xruns in both cases. The preliminary tone check also failed intermittently with no capture running. During one such failure `pw-top` showed two errors on the player node. The cause of the gaps remains open. A zero xrun count alone cannot establish continuity.

A failed `--return` run keeps available recordings and logs in `target/rindra-return.*`. Compare `console.f32` (interleaved Main L/R and Monitor L/R) with `player.log`, the daemon logs and `graph.log` when `pw-top` is installed. `monitor.f32` contains the initial pair test. These virtual tests do not establish physical wiring, independent clock behavior, round-trip latency or Windows playback.
