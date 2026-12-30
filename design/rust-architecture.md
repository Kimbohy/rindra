# Step 18 · Rust architecture

[First playable build](first-playable.md) · [Interactive signal path](signal-path.html) · [Component comparison](technology-review.md) · [Playback tests](performance.md)

Use one Rust workspace for both platforms. Keep the musical rules testable with a simulated clock, fake MIDI ports and a deterministic instrument. An operating system, GUI or plugin API change should leave those tests intact.

![Two layers take the same incoming C4 and send separate velocities to two instrument workers before mixing to Main.](signal-path.png)

## Start with a small workspace

The workspace includes the [application](../src/main.rs), [rindra-core](../crates/rindra-core/src/lib.rs), [rindra-protocol](../crates/rindra-protocol/src/lib.rs) and [rindra-worker](../crates/rindra-worker/src/main.rs). The native worker handles [discovery and offline processing](vst3-baseline.md) and [live playback](live-vst3.md). The [transport](../crates/rindra-transport/src/lib.rs) connects the mixer to each worker.

| Package | Responsibilities | Boundaries |
|---|---|---|
| `rindra-core` | Project and layer identities, scene preparation, MIDI routing, press and pedal ownership, mixer math, offline tests. | Plain Rust data. No window handles, hardware identities, plugin objects or file access. Prepare editable state away from rendering. |
| [`rindra-control`](../crates/rindra-control/src/lib.rs) | Versioned snapshots for inspection. | Share only the fields documented in the [session snapshot](ai-control.md#session-snapshot). Keep device paths, plugin state and models out of this package. |
| [`rindra-mcp`](../crates/rindra-mcp/src/server.rs) | Optional stdio MCP server for Linux. | Read a single chosen session over a local socket. No access to the player's console, worker transport or MIDI queues. |
| `rindra-protocol` | Versioned messages, instance and generation IDs, timed events, audio buffer descriptions, errors and worker health. | Shared by the engine and worker. Define explicit sizes, units and bounds. Keep pointers and Rust object layouts private to each process. |
| `rindra` | The main executable. Separate modules for the UI, session control, storage, device adapters, worker supervision and audio callback. | Compose the core and protocol here. Device, mixer, display and storage implementations can be replaced independently. |
| `rindra-transport` | Shared stereo audio and timed MIDI, one bounded queue per worker. | Platform mappings and wakeups live here. Only the worker waits. |
| `rindra-worker` | One hosted instrument and its native editor per worker process. Run the same executable in a short-lived scan mode for discovery. | Depends on the protocol and its plugin adapter. Keep all plugin code outside the main process. |

A layer routes notes to an instance. Two scenes can reuse one prepared piano. That piano renders once per interval, even if two mixes need it. Two independently editable presets need two instances. Verify the actual [bridge process sharing](audio-engine.md#what-the-player-would-hear) before describing bridged sounds as separately protected.

## How a note reaches Main

The [shared control API](ai-control.md#how-to-develop-a-control) sits on the session controller. The CLI, future desktop interface and optional MCP adapter consume typed snapshots. Keep the adapter in a separate process with its own lifetime. Closing a client's standard input must never close the player's console. Keep protocol and model dependencies out of the engine and workers.

1. **Prepare.** The session controller resolves local devices and plugin identities, validates the project, starts workers and restores their state. Publish a complete routing plan at a block boundary. Keep outgoing destinations alive for releases. Free retired plans outside the audio callback.
2. **Capture.** Each MIDI input writes to its own bounded queue. Convert timestamps to a common sample timeline. On a press, store the original input generation, channel, key and press number with each actual destination, transposed pitch and worker generation. A later release uses that record, including when the pedal is down.
3. **Render.** For a requested interval, send ordered events with offsets within the interval to each worker. Use preallocated shared audio buffers and a bounded event channel. Workers run in parallel. Put editor commands, loading, state capture and restart on a separate control channel. Respect the plugin's thread requirements inside its worker.
4. **Mix.** The device callback reads only completed results with the expected generation, first sample and frame count. Never wait for a worker. The [core mixer](audio-routing.md#offline-mixer-in-rindra-core) routes each accepted result to independent sends. The [live player](audio-routing.md#live-mixer-in-the-cli) applies queued fader edits at block boundaries and renders the assigned mixes together. One device clock drives all stereo pairs. No file access, allocating, blocking locks, logging or plugin calls on this path.
5. **Display.** Send bounded meter and health snapshots to the UI. A slow display can skip an old meter update. Preserve note releases, pedal edges, [Pickup crossings](midi-learn.md#proposed-rules-for-the-application) and Panic independently.

Start with the [one-block worker experiment](audio-engine.md#the-timing-proposal). At 48 kHz, 128 frames add about 2.67 ms of proposed buffering. Prime with silence. If callbacks vary in length, use a fixed delay in samples and split or join intervals in prepared storage. Measure actual callback sizes and the whole key-to-sound path before selecting defaults.

## Failure and recovery

| Event | Action on the audio path | Work outside the audio path |
|---|---|---|
| Queue full and release delivery is uncertain | Signal reset independently of the full queue, silence affected destinations and reject stale audio. | Identify the affected inputs and workers, reconcile state and count the loss. |
| Worker late or stopped | Omit the missing interval. Keep healthy paths aligned. Stop new attacks to a failed generation. | Distinguish a single late result from lost state. Restore a failed worker muted under a fresh generation. Wait for confirmation and fresh attacks. |
| Panic | Silence current and retiring paths, invalidate queued audio, release notes and reset sustain. | Keep unresponsive workers muted. Preserve the project and device assignments. |
| Output lost | Keep the missing destination silent. | Show the saved pair. Ask the musician to restore or explicitly reassign it. |
| Save fails | Continue the active performance. | Keep the last complete revision and show which sound or write failed. During the first build allow state capture between performances if a plugin cannot safely save while playing. |

## Starting adapters and first experiments

Start with the existing [technology review](technology-review.md), [MIDI input study](midi-engine.md#input-to-audio-timing), [editor tests](gui-comparison.md#the-plugin-editor-belongs-to-its-instrument) and [storage plan](project-storage.md#file-format-and-write-sequence). See the [selected versions and replacement tests](implementation-baseline.md).

- Compare CPAL on PipeWire and WASAPI with the same small stereo mixer. Try `midir` and one preallocated input queue per port. Add a Firewheel comparison when two buses are needed.
- Evaluate `vst3-host` inside Rindra's own worker. Test the standalone editor on that exact instance during playback on both systems. See the [component comparison](plugin-hosting.md#reusable-components-to-compare).
- Try Iced first and compare egui with the same meter data. Keep the native editor in its worker. Test a SQLite adapter for the first `.rindra` save and restore. Keep physical port bindings in a local profile.
- Use [Apache-2.0](../LICENSE) for Rindra. Check the [distribution requirements](build-and-release.md#license-and-packaging) against the actual release contents.

## First tests before connecting hardware

Use sample intervals of 128 frames and a synthetic worker that can delay or omit any chosen result. Feed the same events to the core on both platforms. Capture outgoing events before the worker and each audio path before mixing.

| Test | Expected result |
|---|---|
| C4 pressed at sample 127, global transpose changes to +2 at sample 128, C4 released at 128 | First interval gets C4 at offset 127. Next interval gets the original C4 release at offset 0. The next physical C4 starts D4. |
| Piano and strings play C4 at velocity 90 with the [example settings](first-playable.md#the-first-layered-rack) | Piano gets 90 and strings get 37. Each renders once. Moving a gain changes the mix and leaves both velocities intact. |
| Strings result for interval 41 arrives during interval 42 | No strings for 41. Discard the stale result. The piano samples match the same run without a fault. |
| Restart strings while a key is held, then re-enable | The new worker receives no old attack or release. Reconcile the pedal before the next press. |
| Panic with a full MIDI queue and a late worker result | No pending audio can sound after the reset. Keep the failed destination silent. A fresh press can play the healthy instrument. |

Start with the [reference sequence and offline cases](engine-tests.md). For device and timing evidence, complete the [first session](first-playable.md#first-session-to-repeat-on-both-computers) separately on each computer.
