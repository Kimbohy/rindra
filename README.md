# rindra

A free, open-source instrument rack for MIDI keyboard players. The plan is to play one sound or layer several, change scenes without losing sustained notes and control independent stage mixes. Debian is the reference system. Windows 11 x64 is the second development target.

**Status · Engine and output discovery.** The [core](crates/rindra-core/src/lib.rs) routes timed MIDI events and mixes supplied stereo samples in memory. The optional audio build can list native PipeWire outputs on Linux and WASAPI outputs on Windows. Hardware MIDI, instrument plugins and the graphical interface are still ahead.

## Run the first session

From this directory with Rust 2024 support, run the example and tests. The core has no third-party dependencies.

```sh
cargo run --locked --example first_session
cargo test --locked --workspace
```

The [example](crates/rindra-core/examples/first_session.rs) prints eight messages. Two simulated keyboards play C4. When the piano is transposed, its original release still goes to note 60. The next strike goes to 62. The bass keeps its own octave shift. This demonstration is silent.

## Native audio preview

Enable the optional `audio` feature to use CPAL. On Debian the build needs pkgconf, ALSA and PipeWire development files and libclang. See the [Debian package list and Windows build tools](design/build-and-release.md#native-setup-when-needed).

```sh
cargo run --locked --features audio -- outputs
```

This lists output names, default formats and exact IDs without playing sound. Linux excludes the PipeWire aliases that follow the system default.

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
