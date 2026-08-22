# rindra

A free, open-source instrument rack for MIDI keyboard players. The plan is to play one sound or layer several, change scenes without losing sustained notes and control independent stage mixes. Debian is the reference system. Windows 11 x64 is the second development target.

**Status · Engine and native output check.** The [core](crates/rindra-core/src/lib.rs) routes timed MIDI events and mixes supplied stereo samples in memory. The optional audio build opens a selected stereo pair. PipeWire has run on Debian. The Windows WASAPI path has been compile-checked. MIDI capture has been tested with virtual ALSA ports. Physical keyboards, instrument plugins and the graphical interface still need testing or implementation.

## Run the first session

From this directory with Rust 2024 support, run the example and tests. The core has no third-party dependencies.

```sh
cargo run --locked --example first_session
cargo test --locked --workspace
```

The [example](crates/rindra-core/examples/first_session.rs) prints eight messages. Two simulated keyboards play C4. When the piano is transposed, its original release still goes to note 60. The next strike goes to 62. The bass keeps its own octave shift. This demonstration is silent.

## Check MIDI inputs without sound

On Debian the `midi` feature uses the ALSA sequencer and needs pkgconf and libasound2-dev to build. Windows uses WinMM. Run these commands with IDs from the current list.

```sh
cargo build --locked --release --features midi
./target/release/rindra inputs
./target/release/rindra monitor 'INPUT_ID' 'SECOND_ID'
```

Select one to eight different ports. The monitor shows attacks, releases, velocity and sustain (CC64) on all 16 channels. Press Ctrl+C to stop. IDs can change when devices reconnect. Rindra polls port IDs and names every 100 ms and stops a missing or overloaded input independently. Re-run the command with fresh IDs to reconnect. A quick unplug and return with the same identity between polls can go undetected.

On Linux, `cargo test --locked -p rindra --features midi -- --ignored two_virtual_keyboards` exercises two temporary ALSA ports and removes them during capture.

## Native audio preview

Enable the optional `audio` feature to use CPAL. On Debian the build needs pkgconf, ALSA and PipeWire development files and libclang. See the [Debian package list and Windows build tools](design/build-and-release.md#native-setup-when-needed).

```sh
cargo build --locked --release --features audio
./target/release/rindra outputs
```

This lists output names, default formats and exact IDs without playing sound. Linux excludes the PipeWire aliases that follow the system default. On Windows use `target\release\rindra.exe`.

Copy a complete output ID from the list in place of `OUTPUT_ID`. The first command sends two seconds of silence. The second requests a 128-frame buffer and plays a quiet tone left then right. Start with your listening level low.

```sh
./target/release/rindra check 'OUTPUT_ID'
./target/release/rindra check 'OUTPUT_ID' --frames 128 --tone
```

The check uses the endpoint's default sample rate and requires two channels. Omit `--frames` for the backend default. Compare requested frames with the observed callback sizes. Render time covers the signal generator only. The check stops on device loss and never tries a different output.

Run `cargo test --workspace --locked --all-features` for unit and engine tests without opening a device. On Debian, run `./scripts/check-pipewire.sh` after the release audio build to verify stereo playback and output loss on a private virtual sink. See the [test dependencies and measured Debian results](design/pipewire-baseline.md).

## Explore the design

Open the local HTML files in a browser. The previews use simulated inputs and sounds. They work without an audio interface, plugin installation or web server.

| Start here | Try this |
|---|---|
| [First setup](design/first-sound.html) | Choose an output, keyboard and instrument. Save and reopen a sample rack in the same tab. |
| [Rack, Mixer and Live](design/rindra.html) | Change scenes, adjust a level and explore the controls. |
| [Follow one note](design/signal-path.html#layers) | Press the pedal, release C4 and stop the strings. Watch the piano path. |
| [Physical faders](design/midi-learn.html#pickup) | Lower the physical fader to the recalled position before it takes control. |

## Development

1. Read the [first playable scope](design/first-playable.md) and [technology decisions](design/implementation-baseline.md).
2. Check the [development environment and release plan](design/build-and-release.md).
3. Compare the [engine tests and results](design/engine-tests.md) with the [reference sequence](design/note-trace.csv).

The [product design](design/conception.md) records the full sequence of decisions. The [Rust architecture](design/rust-architecture.md) describes the workspace and planned adapters.

## License

Rindra's original code and documentation are licensed under the [Apache License, Version 2.0](LICENSE). Third-party software, plugin names and sound libraries remain subject to their respective terms. The project distributes no commercial instruments, samples or activation data.
