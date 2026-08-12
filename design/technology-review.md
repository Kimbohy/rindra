# Step 09 · Choosing the audio engine and VST3 host

[Product design](conception.md) · [Platform plan](platforms.md) · [Plugin compatibility](plugin-hosting.md) · [Rehearsal tests](performance.md) · [Proposed audio engine](audio-engine.md)

**Design proposal, 17 December 2026.** The first question is whether we can play a piano and strings together, release a sustained chord across a scene change and keep the piano sounding if the strings stop responding. Evaluate the smallest set of components that can answer that question. No Rindra audio, plugin or Windows test has run.

## How we choose

1. **Inspect a released version.** Check supported platforms, source code on the audio path, maintenance, license and what Rindra would have to own. Record unknowns.
2. **Run the same short performance on each candidate.** Start with the device alone, add a native instrument, then add routing and the Windows bridge separately. Change one thing per comparison.
3. **Reject a configuration that loses notes, leaks a monitor return into Main or interrupts healthy instruments during normal play.** Compare measured latency, processor time, memory and maintenance cost among the configurations that pass. Report crash containment separately. Prefer the simplest option that meets the live requirements.

### What stays replaceable

| Part | What the rest of Rindra needs from it | First choice to test |
|---|---|---|
| Device access | Open a specific device and channels. Report the actual sample rate, frame counts, timing and errors. | CPAL with PipeWire on Debian and WASAPI on Windows 11 |
| Mixer | Render one block for the whole rack. Send one instrument to several mixes without playing the plugin twice. | A small fixed routing example, then compare Firewheel on the same device |
| Instrument host | Prepare an instance, handle timed notes and controllers, expose separate audio buses, open its editor and restore its state. | An adapter around `vst3-host` |
| Musical behavior | Track each keyboard's notes and pedal, velocity rules, transpose, scene changes and retiring sounds. | Rindra owns these rules, independently of the three choices above |

The saved project should describe instruments, routes and mixes using Rindra's own identifiers. Keep device identifiers in the local hardware profile. Create plugins and buffers away from the audio callback. Send prepared changes to the mixer at block boundaries. The display reads meter snapshots without holding up the musician.

## Audio device and mixer comparison

| Candidate and license | What we can reuse | Risk and cost of changing it |
|---|---|---|
| [CPAL 0.18.2](https://docs.rs/crate/cpal/0.18.2) · Apache-2.0 | Shared Rust device API. Explicitly enable and select PipeWire on Debian. ALSA is the Linux default. Windows uses WASAPI. | Low replacement cost inside a device adapter. Verify callback timing, channel selection and device loss on each system. |
| [PipeWire 0.10.1 bindings](https://docs.rs/crate/pipewire/0.10.1) or [JACK 0.14.0 bindings](https://docs.rs/crate/jack/0.14.0) · MIT | Investigate direct Linux routing if CPAL cannot expose the required ports. The [PipeWire filter API](https://docs.pipewire.org/group__pw__filter.html) supports individual ports. Check which operations need lower-level bindings. | Additional backend to maintain. Test one only when a specific CPAL limitation appears. Keep the same mixer and performance. |
| [Windows low-latency WASAPI](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio) · OS API | Query supported shared engine periods using IAudioClient3. Consider ASIO separately when a compatible external interface is available. | Windows-specific code. Only compare if the shared CPAL path cannot deliver a stable small period on the actual driver. |
| [Firewheel 0.15.0](https://docs.rs/crate/firewheel/0.15.0) · MIT or Apache-2.0 | An existing Rust mixer graph with custom processing nodes, sends and sums. Its development currently focuses on game audio. | More work to replace if its node types enter saved projects. Check silent instruments, tails, plugin lifecycle and graph changes. Compare against a simple direct mix before adopting it. |

**Why these choices are provisional**

- CPAL [requests a PipeWire latency](https://github.com/RustAudio/cpal/blob/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/src/host/pipewire/device.rs#L174-L183) and [opens WASAPI in shared mode](https://github.com/RustAudio/cpal/blob/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/src/host/wasapi/device.rs#L957-L981). A [fixed buffer request](https://docs.rs/cpal/0.18.2/cpal/enum.BufferSize.html) can yield different callback sizes. Record what arrives on both systems.
- Firewheel's [CPAL output selection](https://github.com/BillyDM/firewheel/blob/6a0d9230aa90c04ee41eb04b7d53003d1d8ec3d7/crates/firewheel-cpal/src/lib.rs#L352-L404) can choose the default output when a saved device is missing. In this revision that branch does not check the output fallback flag. Test reopening a project with its interface unplugged. Keep the saved path silent until confirmed. We can use the graph with our own device adapter.

## VST3 comparison

| Candidate and license | Role | Decision test |
|---|---|---|
| [vst3-host 0.12.0](https://docs.rs/crate/vst3-host/0.12.0) · MIT | First candidate. Existing scanner, standalone editor, state and processing APIs save substantial host work. The [bundled helper rejects editor commands](gui-comparison.md#the-plugin-editor-belongs-to-its-instrument) on both targets. | Test standalone editors in Rindra workers. Keep if timed events, pedal, independent outputs, state and editor work within budget. Contain any changes inside one adapter. |
| [Coupler vst3 0.3.0](https://github.com/coupler-rs/vst3-rs) · MIT or Apache-2.0 and [Steinberg SDK](https://github.com/steinbergmedia/vst3sdk) · MIT | Lower-level fallback for a demonstrated gap. | Highest maintenance cost. We would own unsafe calls, object lifetimes, threading and editor integration. Try a small upstream fix first. |
| [Carla](https://github.com/falkTX/Carla) · GPL-2.0 or later | Independent reference host on Debian. Use the same plugin, bridge and preset to investigate a failure. | Easy to replace as a test tool. Embedding its full host would change the architecture and require a separate license review. |
| [yabridge](https://github.com/robbert-vdh/yabridge) · GPL-3.0 and Wine | Optional, separately installed Windows compatibility path on Linux. Native Windows loads the plugin directly. | Check the exact pair of versions, activation and editor. [Instances of the same VST3 can share a process](https://github.com/robbert-vdh/yabridge#plugin-groups). Test two instances of the same instrument as well as two different instruments. |

These licenses describe upstream components. See the [Apache-2.0 decision and distribution plan](build-and-release.md#license-and-packaging). The first Rust change removed the [deprecated VST 2.4 crate](https://docs.rs/crate/vst/0.4.0).

### What the host source changes about the test

1. **Timing.** The host supports [notes at a frame offset](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L2104-L2126). Its [controller API](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L1597-L1628) can ignore unmapped controllers. Verify that CC64 actually sustains and releases each intended instrument. An accepted command alone proves very little.
2. **Several outputs.** [Bus buffers](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L2413-L2456) can be prepared once and reused. The host [reads the length of a channel](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/internal/plugin_impl.rs#L621-L638) to determine frames. Test shorter callbacks with reusable storage. Check for stale samples and events at the next boundary.
3. **Meters.** Both [render methods](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L2390-L2471) acquire a meter mutex. Keep the processor under one owner's control and measure while opening editors and updating levels. Whether this causes any delay remains unknown.
4. **Crash protection.** The isolated path [prepares a request for every block](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/internal/isolated_plugin_impl.rs#L490-L512) and [waits for a helper response](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/internal/isolated_plugin_impl.rs#L122-L134). Keep that wait off the shared mixer thread. Compare direct hosting with a worker that returns completed blocks through preallocated buffers. If a worker is late, silence only its affected paths and discard late output. Measure the added delay and alignment with direct layers. One extra block at 48 kHz and 128 frames costs about 2.67 ms.

## First experiment when implementation starts

**Debian baseline.** Read-only inspection of the idle laptop showed PipeWire 1.4.2, a 48,000 Hz clock, a configured quantum of 1,024 frames, a 32–2,048 range and no forced quantum. The built-in analog stereo sink was muted and idle. A 1,024-frame block would span 21.33 ms. The [running graph can negotiate a different value](https://docs.pipewire.org/page_man_pipewire-props_7.html). No actual playback latency was measured. Leave system-wide defaults alone.

For a future build, the ALSA and PipeWire development headers and `pkg-config` were absent. ZamEQ2 and ZamVerb were available locally. Wine, yabridgectl and Carla were absent from the command path. These checks require no changes during design.

| Run | Change one thing | What to record |
|---|---|---|
| A · Device | Play a quiet test signal through one selected stereo endpoint. Try the system default, then request 128, 256 and 64 frames at 48 kHz where supported. | Actual frame counts and rate, missed deadlines and output dropouts. Repeat on Windows 11. Keep the smallest stable setting for the next run. |
| B · Instrument | Load the same release and simple preset of a free native VST3 such as [Surge XT](https://github.com/surge-synthesizer/surge) on each OS. Test a local Zam effect separately on Debian. | Replay the same MIDI sequence. Check notes, pedal, open and close the editor while playing, then save and reopen the project. |
| C · Two keyboards | Add a second instance. Hold a chord with the pedal on keyboard A, hold bass on B, change scenes, replay the same pitch on A and lift the pedal. | Only the old chord should decay. Bass must continue without another attack. Repeat with a missing layer in Flexible mode. |
| D · Mixer | Compare the simple mix with Firewheel. Feed the same instrument to Main and Monitor at different gains. Inject a distinctive console return only into Monitor. | Record both buses in memory using test signals. Verify zero return in Main and one render per instrument per block. Confirm real separate outputs later on suitable hardware. |
| E · Windows plugins | Identify the installed Pianoteq format first. With a usable Windows VST3, play the same preset natively on Windows 11, then through the same Wine and yabridge setup in Carla and Rindra on Debian. Repeat with a Kontakt library. | Separate installation, activation, editor, sound and state results. Use the dual-boot laptop for hardware comparisons. Switching operating systems changes more than the bridge. |
| F · Recovery and load | Delay a disposable test instrument while a healthy instrument sustains. Repeat with a worker exit. Then run the [5, 10 and 15 instrument rehearsal](performance.md#rehearsal-sequence). | Record which layers suffer, gaps in either mix, extra buffering, CPU peaks and memory during overlapping sounds. Include two instances sharing a worker where applicable. |
| G · Mixer effects | Compare bypass with [each built-in effect](mixer-effects.md#rehearsal-checks) and then one external effect. Repeat after a sample-rate change. | Check attack timing, allocation, tails, bypass, stereo balance, peaks and zero return signal on Main. |

Use the same device and revision for each pair. Repeat a short run three times after warm-up before doing a full rehearsal. Save the [run sheet](test-run.md) even on failure. Keep a result pending when a machine or plugin is unavailable. Target zero missed deadlines, audible gaps, stuck notes and unintended routing changes in normal play. Aim for under 10 ms from physical key action to sound, with the measurement method recorded.

## Remaining research

[MIDI input and queues](midi-engine.md#input-to-audio-timing), [Rust GUI and editor integration](gui-comparison.md), [project storage](project-storage.md#file-format-and-write-sequence) and [mixer effects](mixer-effects.md#rust-components-to-try) have a first review and proposed tests. Keep CLAP and LV2 as future adapters. See the [chosen starting components](implementation-baseline.md). Playback tests are pending.
