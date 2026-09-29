# First PipeWire output check

On 21 December 2026, Rindra completed 12 short silent runs on the laptop's analog stereo output. Every fixed buffer request matched the observed callback size. CPAL reported zero xruns and the silence generator never exceeded one block period.

## Device and method

- Release build at `3f70ccc`, Rust 1.100.1, CPAL 0.18.2 with the `audio` feature enabled in Rindra.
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

The script starts a private PipeWire server with a virtual stereo output and records its monitor. Both checks passed with the script at `e8fb23a`.

1. At 48 kHz the recorded left and right bursts each lasted about 400 ms, peaked at 0.01 full scale and started 750 ms apart. Only the virtual output received the tone.
2. Removing the selected output during a silent check stopped callbacks. Rindra detected the stall and returned an error. Opening the missing ID again failed even with a spare output available.

The Windows x64 MSVC target passed `cargo check` with WASAPI enabled. Linking, playback and device loss on Windows 11 remain pending. Record follow-up measurements on the [test sheet](test-run.md).

## MIDI to audio on two virtual keyboards

On 21 December 2026, three short runs of the release player at `cdef242` passed on the same Debian machine. Each used two temporary ALSA sequencer sources, midir 0.11.2, the Rindra engine, two built-in sine instruments and the private PipeWire output at 48 kHz stereo f32. No physical keyboard or speakers participated.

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

On 22 December the extended test at `058d455` selected a custom monitor named `phones` and attenuated Main by 20 dB. After the unplug, lowering the monitor send by 20 dB reduced the held A5 to one tenth of its amplitude. Muting the monitor master produced silence. Restoring the send and unmuting brought A5 back before Panic. At 48 kHz and 128 frames, the run recorded 1,250 callbacks, a worst render of 0.082 ms, zero over-budget renders and zero reported xruns.

The render measurement includes event collection, routing, synthesis, mixing and output conversion. The test does not measure physical key-to-sound latency, time to detect a device change, or performance with external plugins. A physical keyboard, sustain pedal and Windows 11 run remain pending.
