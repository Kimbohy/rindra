# Rindra development handoff

Updated 30 December 2026. **MIDI Panic buttons** are implemented. The suggested next step is **live MIDI, instrument and output meters**. This is a working summary for a new session. [Product decisions](design/conception.md) and the linked studies contain the detailed design.

## When the user says “continue”

1. Read [AGENTS.md](AGENTS.md). Run `git status -sb` and `git log --oneline -10`. Check for work newer than this summary, including uncommitted user changes. The last implementation milestone ends at `3ee4855`.
2. Read the [agreed direction and design index](design/conception.md#agreed-direction) and the detailed sections for the feature in progress. Keep confirmed decisions distinct from proposals, examples and test results. A later correction takes precedence over an earlier option.
3. Start at the first unfinished item below. The user prefers autonomous progress on routine decisions and focused local commits after checks and staged review. Respect newer requests.
4. Record new product decisions and corrections in the relevant design notes. Keep this file current with completed work, checks and the next action. Keep machine-specific files, personal racks and plugin binaries out of Git.

## Player progress and next step

See [MIDI routing](design/midi-routing.md) for layer behavior and [audio routing](design/audio-routing.md) for the mixer. The next implementation step is a proposal.

- [x] **Offline mixer** (`3d4846a`). [Worker validation](crates/rindra-core/src/worker.rs) accepts each ticket once. [The mixer](crates/rindra-core/src/mixer.rs) splits the original stereo signal into independent sends, with one-block gain and mute ramps. [Strip tests](crates/rindra-core/tests/mixer.rs) and [player tests](src/audio/play/tests.rs) cover the split and stereo Main compatibility.
- [x] **Custom routing** (`f43f979`). [MixPlan](crates/rindra-core/src/mixer/plan.rs) prepares group buffers, validates routes and orders groups before playback. The private console return can feed only terminal monitors. [Bus tests](crates/rindra-core/tests/buses.rs) include cycles, unassigned mixes, role changes, Panic and stale intervals.
- [x] **Live mixer and saved routing** (`cc286cd`, `28e9b04`, `3a96179`). [Mixer setup](src/audio/play/mix.rs) resolves named buses and sends before playback. [Controls](src/audio/play/mix/controls.rs) queue fader changes for block boundaries. Schema 2 saves logical routing. A local `--mix` choice selects one output or monitor per launch, defaulting to Main. [Recorded tests](design/live-vst3.md#rack-and-recovery-tests) include a saved group and worker retry.
- [x] **Independent pairs on one device** (`bb202d2`, `846c18c`, `666bf89`, `8250621`). [Local pair assignments](README.md#assign-stereo-output-pairs) select distinct output or monitor buses. The [player](src/audio/play/mod.rs) renders all selected mixes in one pass. [Private PipeWire tests](design/pipewire-baseline.md#independent-stereo-pairs) cover channel separation, mutes, device loss and explicit reassignment on restart. Real hardware and simultaneous devices with separate clocks remain untested.
- [x] **Live monitor-only console return** (`0204a18`, `6d713d6`, `8fdf495`). [Local input selection](README.md#monitor-the-console-return) defaults to off. [Capture](src/audio/play/capture.rs) uses the output rate and [bounded buffering](design/audio-routing.md#live-console-return). Only a monitor may receive the return. Input loss silences it until `retry return`. [Recorded checks](design/pipewire-baseline.md#monitor-only-console-return) cover stereo selection, mute, Panic, input loss, no automatic switch and explicit recovery.
- [x] **Keyboard splits** (`118913d`, `b9eb0e8`, `8d4d25f`). [Per-layer key ranges](README.md#split-a-keyboard) apply to physical keys before transpose, together with velocity limits. Schema 3 saves them. Older racks keep the full keyboard. [Simulated workers](src/audio/play/tests.rs) verify overlaps and held releases. [Recorded tests](design/live-vst3.md#saved-keyboard-splits) cover actual VST3 recovery.
- [x] **Per-layer transpose** (`27cc8cf`, `1995035`, `97ae05f`). [Global, Off and fixed semitone shifts](README.md#transpose-individual-layers) apply after key and velocity checks. Schema 4 stores the layer choice. Schemas 1–3 default to Global. Temporary global changes still reset on open. [Recorded intervals](design/live-vst3.md#per-layer-transpose-and-tuning) cover a held note, worker loss, retry and Panic.
- [x] **Per-layer velocity response** (`505f441`, `0c22baf`). [Layer options](README.md#shape-velocity-per-layer) set Linear, Soft, Hard or Fixed and an optional gradual entry. Schema 5 saves the controls. New layers and schemas 1–4 default to immediate linear. [Simulated workers](src/audio/play/tests.rs) check the layered example and repeated releases. [Recordings](design/live-vst3.md#saved-velocity-response) cover reopen, worker loss and retry.
- [x] **Shared sustain and per-layer pedal behavior** (`8dde7f2`, `ebe197c`). [Layer controls](README.md#share-a-sustain-pedal) choose a pedal source, disable sustain or wait for the next press. A controller can supply just a pedal. Schema 6 stores the choices. Schemas 1–5 follow the layer's own input immediately. [Recorded tests](design/live-vst3.md#shared-sustain-after-retry) compare both pedals after worker recovery.
- [x] **MIDI faders with Pickup** (`87deed0`, `ea592f3`, `384e3c0`, `bc12895`). [Per-layer assignments](README.md#control-main-with-a-midi-fader) control direct Main sends. The [control thread](src/audio/play/mix/faders.rs) applies independent Pickup and supports reversed ranges. Schema 7 saves assignments and accepted levels. Schemas 1–6 open with assignments off. [Tests](src/audio/play/tests/faders.rs) check linked sweeps, edits, disconnect, overload and Monitor isolation. [Recordings](design/live-vst3.md#main-fader-pickup) check the resulting peaks.
- [x] **MIDI Learn for Main faders** (`f999414`, `234f9fb`, `b50fe04`). [Learn commands](README.md#learn-a-main-fader) arm a direct Main send and preview the first eligible input, channel, CC and existing links. Confirm keeps links, replace removes the other targets of that control, and cancel keeps the original mappings. [Bounded capture](src/midi/controls.rs) holds the mix through review. Schema 7 stores only confirmed assignments. [Tests](src/audio/play/tests/learn.rs) include a held chord, pedal-up, controller loss and a cancellation before the first poll. [Recordings](design/live-vst3.md#learning-a-main-fader) check saved mappings and Main levels.
- [x] **Live scene switching** (`84799c7`, `c95404f`). [Repeated `--scene` options](README.md#switch-scenes) select prepared instruments. `scenes` lists them and `scene N` changes the destination for fresh notes at a block boundary. The [player](src/audio/play/mod.rs) keeps old releases and shared voices, skips offline layers and keeps the previous scene when none are ready. [Recall](src/audio/play/mix/scenes.rs) remembers direct Main levels and mutes, resets live transpose, cancels pending Learn and rearms Pickup. Schema 8 saves the list and opens on scene 1. Racks without an explicit list still save as schema 7. [Simulations](src/audio/play/tests/scenes.rs) and [recordings](design/live-vst3.md#switching-prepared-scenes) cover overlapping notes, pedal behavior, unavailable workers and recovery.
- [x] **Per-scene recall settings** (`680de3c`, `9b664f4`). [Settings](README.md#configure-scene-recall) select a global or fixed starting pitch, Main recall (default on) and live transpose recall (default off). The [player](src/audio/play/mix/scenes.rs) remembers live shifts only during the current show. [Schema 9](design/project-storage.md#implemented-rack-snapshots) saves configuration and intentional Main levels. [Rack tests](src/audio/play/rack/tests/recall.rs) cover saving from another scene, failed publication and later edits. [Recordings](design/live-vst3.md#per-scene-recall-settings) check the pitches and Main levels after reopening and on return.
- [x] **MIDI scene buttons** (`6457396`, `8a6dd04`). [Momentary CCs](README.md#switch-scenes-with-midi-buttons) on a keyboard or dedicated controller select Next, Previous or a scene number. [Press queues](src/midi/buttons.rs) keep buttons separate from sustain, notes, faders and Learn. The [player](src/audio/play/mix/controls.rs) resolves each press after the previous scene reply. Navigation stops at the ends. [Schema 10](design/project-storage.md#implemented-rack-snapshots) saves assignments. [Tests](src/audio/play/tests/buttons.rs) cover a sustained chord, rejected changes, pending presses and disconnection. [Recordings](design/live-vst3.md#midi-scene-buttons) use a third virtual MIDI input after reopening.
- [x] **MIDI Learn for scene buttons** (`2bc9baa`, `b86f3ea`). [Learn](README.md#learn-a-scene-button) captures a fresh press for Next, Previous or direct selection. Replacing an existing button or linked faders requires `learn replace`. Confirming while held waits for a release before the next switch. [Tests](src/audio/play/tests/buttons/learn.rs) cover cancellation, unplug, conflicts and a second button changing scenes. [Rack tests](src/audio/play/rack/tests/buttons.rs) verify snapshots before and after confirmation. [Recordings](design/live-vst3.md#learning-scene-buttons) use a dedicated controller learned during playback and reopened in schema 10.
- [x] **MIDI Panic buttons** (`b8a7b17`, `3ee4855`). [Learn Panic](README.md#assign-a-panic-button) or assign one or more momentary CCs with `--panic-cc`. Assigned Panic buttons stay active throughout Learn and bypass the queues. [Player tests](src/audio/play/tests/buttons/panic.rs) cover pending switches, an offline worker, full queues, held notes, confirmation and independent pairs. [Schema 11](design/project-storage.md#implemented-rack-snapshots) saves only confirmed sources. [Recordings](design/live-vst3.md#midi-panic-button) check silence and a fresh A4 after reopening.
- [ ] **Start here.** Add a live CLI command to [find a silent signal](design/first-sound.md#find-a-silent-signal). Show recent MIDI input activity, sound from each instrument before its sends and the level of each assigned stereo output after mixing. Distinguish muted or unassigned Main from an offline instrument. Keep the [audio callback](src/audio/play/mod.rs) bounded and publish readings for the control thread without allocation, formatting or waits. Test a sustained note after key release, a muted Main with a live Monitor, an offline or retried worker and Panic. Verify against the recorded output. Decide how long to retain activity and peaks.

## What exists

| Area | Implementation and evidence |
|---|---|
| Musical core | [Rust engine](crates/rindra-core/src/engine.rs) and [tests](crates/rindra-core/tests) cover timed MIDI, scenes, held notes, sustain, velocity, transpose, controller pickup and worker generations. The live CLI uses the same scene command. |
| Devices and live player | [CLI guide](README.md#mix-instruments-and-monitors) and [PipeWire tests](design/pipewire-baseline.md). Multiple MIDI inputs, sine preview, native VST3 layers, prepared scenes with configurable recall and learnable MIDI buttons for scenes and Panic, key and velocity ranges, velocity curves and ramps, shared sustain, MIDI Learn and Pickup for Main faders, groups, independent mixes, live sends and masters, multiple stereo pairs on one device, optional private console capture, global and per-layer transpose. |
| Plugin isolation | [Scanner and probe](design/vst3-baseline.md), [live results](design/live-vst3.md) and [shared transport](crates/rindra-transport/src/lib.rs). One process per instance. Keep allocation, disk access, plugin calls and blocking waits out of the device callback. |
| Rack files | [Schemas 7–11 with schema 1–6 import](design/project-storage.md#implemented-rack-snapshots), [storage](src/audio/play/rack.rs) and [recovery](src/audio/play/recovery.rs). Capture at preparation, import presets, save a new verified SQLite file, reopen by class/vendor/version and retry one offline layer on fresh notes. No live patch editor, overwriting, drafts or revision history yet. |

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
./scripts/check-pipewire.sh --pairs
./scripts/check-pipewire.sh --return
./scripts/check-pipewire.sh --vst3
RINDRA_TEST_VST3_RATE=44100 ./scripts/check-pipewire.sh --vst3
```

MIDI Panic passed formatting, Clippy, the release build and 165 workspace tests in each of debug and release on Debian. The seven ignored checks passed separately, including both Nekobi worker tests, the virtual keyboard unplug and all four private PipeWire modes. [Four VST3 recordings](design/live-vst3.md#midi-panic-button) passed at 44.1 and 48 kHz with 128 and 256 frames. The known DPF controller and teardown warnings remain. Physical keyboards, faders and foot controllers remain untested.

An earlier 48 kHz / 128-frame trial failed the initial C4 hold check before the scene sequence. The recording has two 128-frame gaps. The [diagnostic notes](design/live-vst3.md#switching-prepared-scenes) include the frame positions and graph errors. Local evidence is under `target/rindra-vst3.s3oMco`. That revision used four onset times relative to the initial C4. The recall checks use seven. Use the matching [recording check](scripts/check-live.py) for each revision.

[Scene commands](src/audio/play/mix/controls.rs) use one request and reply at a time. Console commands and saves wait for the audio thread's decision. Keep all workers rendering for tails. The [settings](src/audio/play/mix/settings.rs) are separate from the remembered shifts and Main levels. Keep the saved levels stable between a scene request and its reply. The [background writer](src/audio/play/rack.rs) supplies the verified snapshot to the control thread. Accept its saved levels without overwriting later performance edits. Keyboard routes, pedal settings, mappings, group sends and bus masters remain shared.

The [MIDI callback](src/midi/buttons.rs) tracks every eligible button's down state even before assignment. A per-source revision invalidates queued presses on reassignment. Keep press capture bounded and publish the revision before disarming Learn. Other mapped buttons stay active during review. The control thread skips button dispatch on a scene reply poll so console commands and completed saves can proceed.

[Panic](design/midi-engine.md#disconnect-and-panic) uses one atomic counter shared by console, MIDI and the player. Scene requests carry its value from submission. Earlier switches still pending at the reset are cancelled. An already selected scene, live pitch, output assignments and private return stay in place. Assigned Panic buttons cannot become Learn candidates. Use `--panic-cc off` or an explicit replacement list at startup to release those sources.

[Main faders, scene buttons and Panic](src/audio/play/mix/faders/learn.rs) share one Learn draft. The [capture word](src/midi/controls.rs) includes a button mode bit alongside the generation and candidate. A trailing `--controller N` can supply any of these controls. Once assigned and saved it becomes an ordinary rack input. Keep the capture generation separate from worker generations. An older queued position must never supersede the last captured position after cancellation.

**Nekobi tuning on Linux** (`34cea2c`). The [shared loader](crates/rindra-worker/src/plugin.rs) prepares the sample rate before constructing the playing instance of Nekobi 1.1.0 at rates other than 44.1 kHz. Keep the setup on Panic as well as startup and retry. The [recording check](scripts/check-live.py) now rejects both a sharp initial C4 and a sharp A4 after Panic. All [six recordings](design/live-vst3.md#nekobi-sample-rate-setup) passed at 44.1 or 48 kHz with 128 or 256 frames. Recheck the workaround when updating Nekobi or `vst3-host`.

Two earlier [output-pair checks](design/pipewire-baseline.md#additional-output-pair-checks-on-28-december) had discontinuities at block boundaries. The latest run passed.

In the earlier split series the final three 128-frame and three 256-frame Nekobi recordings passed. Two earlier 128-frame checks failed. One retained recording has two 128-frame gaps and PipeWire graph errors despite zero reported output xruns. The cause is open. See [VST3 timing and diagnostics](design/live-vst3.md#timing-and-diagnostics) and `target/rindra-vst3.*`. Compare with `RINDRA_TEST_VST3_FRAMES=256 ./scripts/check-pipewire.sh --vst3`. The same 128-frame gap threshold applies.

In the original console series, all four 256-frame recordings and the last five 128-frame trials passed. At 128 frames two earlier recordings had a gap on all channels despite zero reported output xruns. The tone check also failed intermittently before capture, including once with `--play`, which passed on rerun. See [measurements and diagnostics](design/pipewire-baseline.md#monitor-only-console-return). To investigate, run `RINDRA_TEST_RETURN_FRAMES=128 ./scripts/check-pipewire.sh --return` and compare the failed recording with the PipeWire graph and player logs under `target/rindra-return.*`.

One early four-channel trial reported unequal left and right samples within a sine pair. The cause is unknown. All 21 subsequent trials passed, including four final `--pairs` runs. See the [measurements and diagnostics](design/pipewire-baseline.md#independent-stereo-pairs). If it recurs, compare the reported frame range with the disconnect time using the saved recordings and logs under `target/rindra-pairs.*`.

A temporary allocator counter measured zero heap calls during 10,000 offline blocks with 15 simulated instruments, two groups, Main, two monitors and a console return. Physical keyboard latency, sustained stage loads and real multi-output hardware remain unmeasured. The 2.67 ms worker delay at 48 kHz and 128 frames is only part of total latency. A local two-layer example is at `.rindra-local/Keys.rindra`.

The Windows workspace check and release core build passed on Linux using the local Rust sysroot. The workspace check bypassed native SQLite compilation. Native building, linking and playback on Windows 11 remain pending.

```sh
source .rindra-local/windows-env.sh
LIBSQLITE3_SYS_USE_PKG_CONFIG=1 cargo check --locked --workspace --all-features --all-targets --target x86_64-pc-windows-msvc
cargo build --locked --release -p rindra-core --target x86_64-pc-windows-msvc
```
