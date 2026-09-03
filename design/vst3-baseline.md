# Native VST3 discovery and offline processing

**Debian 13 x86-64 · 21 December 2026 · release build at `bfe979c`.** Rindra scanned all 17 installed Zam 4.2.0 bundles. Two native instruments and 14 of the 17 effects produced a finite signal on each of three trials. The remaining three effects had reproducible issues. No speakers, physical MIDI devices, editor windows, saved sessions or Windows bridges were involved.

## What runs where

The [application](../src/plugins/mod.rs) walks folders and starts the sibling [worker](../crates/rindra-worker/src/main.rs) for one absolute path. The worker checks the [protocol](../crates/rindra-protocol/src/lib.rs) header before opening the module. Control messages use UTF-8 JSON, a four-byte protocol marker and a little-endian 32-bit payload length capped at 256 KiB. The application only accepts a response after a clean worker exit.

- `scan` uses a fresh worker for each bundle and a ten-second deadline. It reads all audio classes from the factory. It skips controller classes, reports errors, then continues with the remaining bundles. Results are currently regenerated on demand.
- `probe` scans one bundle and checks the selected class ID. A fresh worker gets 30 seconds to load that exact class, run [one second of audio](../crates/rindra-worker/src/probe.rs) and stop. The application receives measurements. No plugin audio enters the live mixer.
- A worker runs with the user's permissions. Use trusted plugins. The deadline covers the direct child. A plugin that starts independent processes can leave them running. Plugin output written to the control pipe can invalidate a reply.

## Observations

Each render used 375 blocks of 128 frames at 48 kHz, counting samples from zero. The threshold was −120 dBFS. Instruments received note 60 on channel 1 at sample 32 with velocity 96 and a release at sample 19,232. The worker also sent mapped CC64 down and up at samples 9,600 and 28,800. Effects received a 0.1 impulse at sample 32 on each active input channel.

| Plugin | First sample above threshold | Peak | Reported latency in samples |
|---|---:|---:|---:|
| Kars 1.1.0 | 32 | 0.897051 | 0 |
| Nekobi 1.1.0 | 38 | 0.117789 | 0 |
| ZamVerb 4.2.0 | 32 | 0.050000 | 0 |
| ZaMaximX2 4.2.0 | 512 | 0.100000 | 480 |

Kars and Nekobi came from Debian's `dpf-plugins-vst3` package 1.7+ds-3 extracted locally for the tests. Both advertised a mono output and a CC64 mapping. Only Nekobi advertised an editor. Confirm sustain behavior, editor usability and sample timing independently. The first signal can include background noise or an instrument's attack. These measurements cannot establish key-to-sound latency.

| Needs investigation | Observed on every trial |
|---|---|
| ZamAutoSat | The adapter rejected initial controller state synchronization with code 0x4. |
| ZamEQ2 | The worker stopped on a non-finite output at sample 0, before the test impulse. |
| ZamGrains | Processing completed with no signal above threshold. A different stimulus or preset may be needed. |

The cause of each result is still open. Compare these cases with another host before assigning a plugin or adapter fault.

## Reproduce the isolation test

Follow the [workspace build instructions](../README.md#find-native-vst3-plugins). On Linux with Bash, a C compiler and GNU timeout, run the [test script](../scripts/check-vst3.sh) from the project root. It defaults to the installed ZamVerb bundle. The second command shows an alternative when Nekobi is installed.

```sh
./scripts/check-vst3.sh
./scripts/check-vst3.sh /usr/lib/vst3/Nekobi.vst3
```

The script makes a temporary copy of a trusted single-class test bundle and builds two small test modules. One aborts during factory lookup and the other sleeps for a minute. Rindra reported the abort, terminated the stalled worker after ten seconds, listed the third bundle and successfully probed its specific class ID. The mixed scan intentionally exits with a failure status.

The Windows x64 MSVC workspace passed `cargo check`. Windows execution and live audio from a persistent worker remain pending. The next test should keep a healthy instrument audible while another worker stalls or exits during playback.
