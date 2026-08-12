# Step 19 · Implementation decisions

[Build scope](first-playable.md) · [Architecture](rust-architecture.md) · [Development and release](build-and-release.md) · [First tests](engine-tests.md)

**Decision record · 21 December 2026.** These choices supersede the open questions in earlier reviews about licensing, development order and which components to try first. Add each library only when its job begins. A failed playback test can rule out an adapter. The first change needs only Rust's standard library.

## Behavior to preserve

Keep the [one-instrument session](first-playable.md#first-session-to-repeat-on-both-computers) as the first playable milestone. Reopen the rack directly after successful setup. Show Setup when a sound or device needs attention. Keep Panic accessible. The table also covers later milestones so the first engine can accommodate them.

| Decision | Starting behavior |
|---|---|
| Instruments | One worker per independent instance. Several routes can share an instance. Offer fewer loaded layers before reducing protection. Preserve the full arrangement. |
| Routing | Apply splits before transpose. Start with the whole keyboard, velocities 1–127, Immediate entry and linear response. Gradual is an explicit layer choice. Follow global transpose unless a layer chooses Off or Custom. |
| Sustain | Follow a held pedal immediately unless the layer chooses Next press or ignores it. Preserve original note and pedal release destinations. Never replay held keys into a new layer. |
| Scene recall | Remember Main faders on return and reset live transpose to the configured value by default. Both choices are per scene. Only Settings changes the saved starting pitch. |
| Physical faders | Use [Pickup](midi-learn.md) from both directions. Crossing a marker captures the level without a jump. Track linked targets separately. Scale and Jump can follow later. |
| Missing sounds | Flexible mode plays every ready layer. When a nonempty destination has none, keep the current scene and setlist position. With no prior scene show the unavailable sounds. Recovered workers require confirmation and fresh attacks. |
| Outputs | Discover devices automatically, then bind the confirmed pair. Keep a missing pair silent. Reject any direct or indirect route from the console return to Main. |

## Libraries and replacement tests

Keep toolkit, hosting and backend types out of the musical model. The versions below are the inputs to the dependency check.

| Job | First choice | When to revisit |
|---|---|---|
| Audio | [CPAL 0.18.2](https://docs.rs/crate/cpal/0.18.2/features) with explicit PipeWire selection on Debian and WASAPI on Windows 11. One fixed stereo mixer initially. | Test direct adapters if endpoint identity, timing or channel access fails. Compare Firewheel when adding multiple buses. |
| MIDI | [midir 0.11.2](https://crates.io/crates/midir/0.11.2) and [rtrb 0.4.1](https://docs.rs/crate/rtrb/0.4.1). One bounded queue per input within the host process. | Verify disconnect, timestamps and release delivery under load. Add platform device watching where necessary. |
| Plugins | [vst3-host 0.12.0](https://crates.io/crates/vst3-host/0.12.0) inside Rindra's worker, default features off. Use a separate short-lived scan process. | Prove timed notes, sustain, state and editor on the same instance. Try a contained upstream change, then [lower-level bindings](https://github.com/coupler-rs/vst3-rs) if needed. |
| Display | [Iced 0.14.0](https://docs.rs/crate/iced/0.14.0/features) with tiny-skia and thread-pool, plus X11 and Wayland on Linux. Keep the wordmark intact. | Measure CPU, memory, touch and frame times. Compare wgpu and egui on the [same mixer](gui-comparison.md#a-common-mixer-test). |
| Projects | [rusqlite 0.44.0](https://crates.io/crates/rusqlite/0.44.0) with bundled SQLite. One versioned project file with opaque plugin state. Separate local profiles, backups and drafts. | Require interrupted-write recovery, preserved missing patches and the [two-system round trip](project-storage.md#debian-to-windows-and-back). |
| Worker control | Private child pipes with length-delimited, versioned messages. [Serde 1.0.230](https://crates.io/crates/serde/1.0.230) with derive and [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157) for control metadata. Transfer opaque state separately with bounds checks. | Keep parsing, formatting, editor and state calls away from audio. Reject incompatible protocols before enabling a worker. |
| Worker audio | Per-worker shared buffers. Use [rustix 1.1.6](https://crates.io/crates/rustix/1.1.6) with Linux [memfd](https://man7.org/linux/man-pages/man2/memfd_create.2.html) and [windows-sys 0.61.2](https://crates.io/crates/windows-sys/0.61.2) with a [Windows file mapping](https://learn.microsoft.com/en-us/windows/win32/memory/sharing-files-and-memory). | Test ownership, bounds, publication order, shutdown and stale results. Keep unsafe platform operations inside reviewed adapters. |

## Three risks to test early

1. **Output fallback.** CPAL's PipeWire code [targets a node by serial](https://github.com/RustAudio/cpal/blob/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/src/host/pipewire/device.rs#L170-L172) and [sets DONT_RECONNECT on non-default devices](https://github.com/RustAudio/cpal/blob/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/src/host/pipewire/stream.rs#L792-L799). Resolve the saved physical pair on each open. Change the system default and unplug the interface while playing. Reject a setup that silently moves audio to another device.
2. **Editor and sustain.** The candidate's [window code](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/window.rs#L151-L185) can take the plugin lock. Its [controller API](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L1610-L1629) can ignore unmapped controls. Listen for CC64 sustain and release while reopening an editor. Measure missed blocks.
3. **Windows sounds.** Start with a locally installed [Surge XT](https://surge-synth-team.org/surge-xt/) VST3 on each OS. Check the Windows Pianoteq build and activation. If it includes VST3, compare the same preset on Windows 11 and through a separately installed bridge on Debian. [Upstream cautions](https://github.com/robbert-vdh/yabridge#common-issues) against yabridge 5.1.1 with Wine 10.x. Check version compatibility and process sharing before relying on the bridge. Repeat for one Kontakt library and the identified organ.

## Dependency check

The [inventory](dependency-review.csv) covers normal and build dependencies from an isolated Cargo resolver exercise on Debian. Each row identifies a unique crate and version. Blank cells indicate absence from a target tree.

| Target | Direct | Transitive | Total |
|---|---:|---:|---:|
| Debian · x86_64-unknown-linux-gnu | 9 | 202 | 211 |
| Windows 11 · x86_64-pc-windows-msvc | 9 | 139 | 148 |

Cargo 1.100.1 resolved 233 unique pairs across these trees, excluding the probe itself. The [target feature trees](https://doc.rust-lang.org/cargo/commands/cargo-tree.html) showed PipeWire and Iced's Linux window features only on Linux. The host brings its own rtrb 0.3.6. Keep its queue types private. Both application builds and all playback tests are pending.

To repeat, resolve the exact versions above in an isolated Rust 2024 package. Omit default features on Iced, vst3-host and rusqlite. Enable rustix features `fs` and `mm` only on Linux. On Windows select `Win32_Foundation`, `Win32_Security`, `Win32_System_Memory` and `Win32_System_Threading`. For each target use `cargo tree --locked --target TARGET -e normal,build --prefix none --format "{p}"` and match unique names and versions with licenses from [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html). Transitive versions may change. Regenerate from Rindra's own lockfile before shipping.
