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
