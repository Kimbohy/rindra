# Rindra development handoff

Updated 22 December 2026. The **offline stereo mixer and routing graph** are complete. Next, **expose mixer controls in live playback and save logical routing**. This is a working summary for a new session. [Product decisions](design/conception.md) and the linked studies contain the detailed design.

## When the user says “continue”

1. Read [AGENTS.md](AGENTS.md). Run `git status -sb` and `git log --oneline -10`. Check for work newer than this summary, including uncommitted user changes. The last implementation milestone ends at `254e027`.
2. Read the [agreed direction and design index](design/conception.md#agreed-direction) and the detailed sections for the feature in progress. Keep confirmed decisions distinct from proposals, examples and test results. A later correction takes precedence over an earlier option.
3. Start at the first unfinished item below. The user prefers autonomous progress on routine decisions and focused local commits after checks and staged review. Respect newer requests.
4. Record new product decisions and corrections in the relevant design notes. Keep this file current with completed work, checks and the next action. Keep machine-specific files, personal racks and plugin binaries out of Git.

## Next milestone · mixer engine

Read [audio routing](design/audio-routing.md), [audio engine](design/audio-engine.md) and [mixer effects](design/mixer-effects.md). The [routing study](design/audio-routing.html) illustrates intended behavior. The sequence below is a suggested implementation order.

- [x] **Offline mixer** (`62cfcff`). [Worker validation](crates/rindra-core/src/worker.rs) accepts each ticket once. [The mixer](crates/rindra-core/src/mixer.rs) splits the original stereo signal into independent sends, with one-block gain and mute ramps. [Strip tests](crates/rindra-core/tests/mixer.rs) and [player tests](src/audio/play/tests.rs) cover the split and stereo Main compatibility.
- [x] **Custom routing** (`254e027`). [MixPlan](crates/rindra-core/src/mixer/plan.rs) prepares group buffers, validates routes and orders groups before playback. The private console return can feed only terminal monitors. [Bus tests](crates/rindra-core/tests/buses.rs) include cycles, unassigned mixes, role changes, Panic and stale intervals.
- [ ] **Start here.** Expose mixer controls and persist logical routing with backward compatibility for schema 1. [Player::prepare and Player::block](src/audio/play/mod.rs) currently set only per-instrument Main levels and call `mix_iter` for one stereo pair. Read the [offline mixer contract](design/audio-routing.md#offline-mixer-in-rindra-core) and [rack storage](src/audio/play/rack.rs). Prepare custom routes before playback, apply level and mute edits at block boundaries and keep output assignments local. Verify old racks and isolated worker retries. Live console capture is still pending.
- [ ] Support independently addressable output pairs. [Stream preparation](src/audio/stream.rs) and the current player assume exactly two channels. Test distinct virtual channels, device loss and explicit reassignment. Never merge a private mix into Main or silently switch devices. Multiple independently clocked devices need separate validation.

## What exists

| Area | Implementation and evidence |
|---|---|
| Musical core | [Rust engine](crates/rindra-core/src/engine.rs) and [tests](crates/rindra-core/tests) cover timed MIDI, scenes, held notes, sustain, velocity, transpose, controller pickup and worker generations. The live CLI uses one scene. |
| Devices and live player | [CLI guide](README.md) and [PipeWire tests](design/pipewire-baseline.md). Multiple MIDI inputs, sine preview, native VST3 layers, per-layer gain and velocity ranges, one stereo output, transpose and Panic. |
| Plugin isolation | [Scanner and probe](design/vst3-baseline.md), [live results](design/live-vst3.md) and [shared transport](crates/rindra-transport/src/lib.rs). One process per instance. Keep allocation, disk access, plugin calls and blocking waits out of the device callback. |
| Rack files | [Schema 1](design/project-storage.md#implemented-rack-snapshots), [storage](src/audio/play/rack.rs) and [recovery](src/audio/play/recovery.rs). Capture at preparation, import presets, save a new verified SQLite file, reopen by class/vendor/version and retry one offline layer on fresh notes. No live patch editor, overwriting, drafts or revision history yet. |

## Decisions to carry forward

- Free and open source, Apache-2.0, Rust 2024. Debian first, other Linux distributions where practical and Windows 11 x64 as the second target. Defer macOS plugin support. Keep [adapters replaceable](design/rust-architecture.md).
- Aim for 5–15 instruments on multiple keyboards. Flexible mode plays ready layers and warns about missing ones. Under load, suggest fewer active layers first, preserve isolation and keep the complete arrangement saved.
- [MIDI and scenes](design/midi-engine.md) use global transpose by default with instrument overrides. Sustain sharing is optional. New layers follow the pedal immediately by default, with a per-layer Next press choice. Held notes keep their original releases. Use [Pickup](design/midi-learn.md) for absolute faders. Default scene recall remembers faders and resets temporary transpose. Only settings change starting transpose.
- Keep the [Rack, Mixer and Live views](design/rindra.html) simple and fluid. Keep the [wordmark](design/logo/rindra.svg) together with the narrow split in the n. HTML studies are simulations. The desktop GUI, native plugin editors, built-in effects with dedicated visual editors, external effects and full live scene/setlist controls remain ahead. See [first playable goals](design/first-playable.md).
- The musician wants Windows Pianoteq, Kontakt and a B3 organ. The exact organ is unconfirmed. [Windows plugins on Linux](design/plugin-hosting.md) and real commercial libraries are unverified. Keep [Windows tests](design/platforms.md) separate from Debian results.

## Build and verify

From the repository root on this Debian machine, use the local environment when available. On another machine use [native prerequisites](design/build-and-release.md#native-setup-when-needed). The ignored `.rindra-local/` directory is machine-specific.

```sh
if [ -f .rindra-local/audio-env.sh ]; then source .rindra-local/audio-env.sh; fi
cargo test --locked -p rindra-core
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked --release --workspace --all-features
cargo build --locked --release --workspace --all-features
```

For live changes, build both release binaries as above. The [private PipeWire checks](design/live-vst3.md#reproduce-on-linux) use virtual MIDI and recorded audio. The local synth path below is for this checkout. Use a trusted Nekobi bundle if the fixture is absent.

```sh
export RINDRA_TEST_SYNTH="$PWD/.rindra-local/fixtures/usr/lib/vst3/Nekobi.vst3"
cargo test --locked --release -p rindra --all-features two_virtual_keyboards_survive_one_unplug -- --ignored
cargo test --locked --release -p rindra-worker -- --ignored
./scripts/check-pipewire.sh --play
./scripts/check-pipewire.sh --vst3
```

The mixer changes passed formatting, Clippy, the release build and 77 workspace tests in each of debug and release on Debian. The five environment-specific tests also passed separately. The recorded PipeWire Main checks reported zero xruns and the healthy instrument had no gap during the Nekobi stall, exit and retry test. Earlier trials also restored Kars. The known DPF controller and teardown warnings remain.

A temporary allocator counter measured zero heap calls during 10,000 offline blocks with 15 simulated instruments, two groups, Main, two monitors and a console return. Physical keyboard latency, sustained stage loads and real multi-output hardware remain unmeasured. The 2.67 ms worker delay at 48 kHz and 128 frames is only part of total latency. A local two-layer example is at `.rindra-local/Keys.rindra`.

The Windows workspace check and release core build passed on Linux using the local Rust sysroot. The workspace check bypassed native SQLite compilation. Native building, linking and playback on Windows 11 remain pending.

```sh
source .rindra-local/windows-env.sh
LIBSQLITE3_SYS_USE_PKG_CONFIG=1 cargo check --locked --workspace --all-features --all-targets --target x86_64-pc-windows-msvc
cargo build --locked --release -p rindra-core --target x86_64-pc-windows-msvc
```
