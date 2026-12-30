# AI-assisted setup and control

[Product direction](conception.md#agreed-direction) · [Architecture](rust-architecture.md) · [Current progress](../HANDOFF.md#player-progress-and-next-step)

**Decision.** Make AI assistance optional. A musician can play, edit, save and recover a rack offline without an account, model or subscription. Start with an external assistant that understands the [Model Context Protocol (MCP)](https://modelcontextprotocol.io/docs/learn/architecture). Keep the choice of a local model or cloud service with the musician. Embedded chat and voice input can follow the same permission rules later.

## What the musician can ask

| Request | Evidence or proposed action |
|---|---|
| “Why can I hear the piano only in my headphones?” | Follow the last MIDI event through scene membership, key and velocity ranges, instrument signal, sends, masters and assigned pairs. Say when a reading has expired. A meter cannot verify a cable or speaker. |
| “Give me less piano in Monitor.” | Show which instrument and send would change, the old and new dB values and whether Main is affected. Let the musician approve, audition and undo. |
| “Set up two keyboards with strings on harder notes.” | Propose input roles, available instruments, a split, velocity response and pedal routing. Flag missing plugins or ambiguous devices. Test with fresh notes before saving a copy. |
| “Prepare Sunday's songs.” | Draft scenes and a setlist from available sounds. Keep held notes, manual scene changes and Panic under the player's control. |
| “Why is audio dropping out?” | Inspect timing, worker health and device errors when available. Separate measured failures from suggestions such as increasing the buffer. |

The first diagnostic path is available through [Linux session inspection](../README.md#ask-an-assistant-to-inspect-a-live-session). The assistant sees instrument numbers and types. The musician identifies which layer is the piano. Changes, setlists and performance analysis remain goals. The [handoff](../HANDOFF.md) records current progress.

## Access and approval

Sharing starts off for every session. Rindra owns permissions. A tool description, a model response or a saved rack cannot grant access.

| Mode | Allowed behavior |
|---|---|
| Assistant | Inspect the selected session, explain readings and suggest changes. Read-only. |
| Setup | Prepare a bounded change, display the exact before and after values in Rindra and wait for local approval. Recheck the target and its current state before applying once. |
| Live | Read-only by default. Any future exception must identify the allowed control, range and session. Keep Panic and manual controls immediately available. |

For changes, record the proposal, decision and actual result locally. Offer undo for reversible edits. Discard stale, rejected or expired proposals. Cancel pending changes on Panic, disconnect or revocation. Save a new verified copy only with approval. Do not give a model raw console input, shell execution, unrestricted file access, arbitrary plugin loading or authority to approve its own request.

Treat bus labels and other user content as data. Share only fields needed for the chosen task. Keep raw audio, plugin state, paths, physical device identifiers and credentials private. A local connection to an assistant does not determine where that assistant sends its context. Explain the visible fields before enabling access.

## Session snapshot

During playback, `status` prints one JSON object on its own line. The [version 1 types](../crates/rindra-control/src/lib.rs) are independent of rack storage. The CLI and [signal meters](../src/audio/play/meters.rs) read the same data. Numbers for scenes, instruments, MIDI inputs, channels and stereo pairs start at one.

| Field | Meaning |
|---|---|
| `version`, `sample_rate_hz` | Schema number and rate of the selected output. |
| `scenes` | Each list contains the instrument numbers selected for new notes. A rack without explicit scenes has one list. |
| `midi` | Most recent supported MIDI message within one second, idle or disconnected, per input. A message can be filtered out or consumed by Learn. |
| `instruments` | Input, sine or VST3, inclusive key and velocity ranges, pedal input, transpose mode and pre-send signal. An offline instrument has stopped contributing. An online instrument may be silent. |
| `mix` | Accepted bus masters and sends in dB with mute flags. Sources are decimal instrument numbers, group names or `return`. An edit may still be waiting for the next block. |
| `outputs` | Assigned bus names and pair numbers with rendered mute flags, stereo peaks and limiting. A missing Main assignment means no pair carries Main. |
| `audio` | Latest rendered block age in milliseconds, active scene if selected and global transpose in semitones. After expiration, overflow or a pending Panic reset, `audio` and output readings are null and instrument signals are `unavailable`. |

The peak window is at most 200 ms. A null left or right dBFS value inside a valid peak means silence on that channel. A silent channel and an unavailable reading require different diagnostics. See the [timing rules](audio-routing.md#live-meters) and [tests](../src/audio/play/tests/meters.rs).

## Read-only MCP on Linux

The [player](../src/audio/play/inspect.rs) creates a fresh temporary directory with mode `0700` and a Unix socket only when launched with `--inspect`. An open session shares the snapshot with processes that can access that directory, including others running as the same user. Nothing listens on a network port. `inspect off` revokes access even if the ordinary command queue is full. A new player launch is required to share again.

The [adapter](../crates/rindra-mcp/src/server.rs) uses the [official Rust SDK](https://github.com/modelcontextprotocol/rust-sdk) over stdio. Its only tool, `rindra_status`, takes no arguments. The launcher supplies the socket path. Each call opens a fresh connection, reads one reply, checks the version and decodes the shared type. Tool results include structured JSON and a text copy. An expired connection or invalid reply produces an error without cached readings.

The control thread accepts at most one connection every 50 ms outside pending scene switches. It never reads client data. It writes at most 64 KiB in nonblocking mode and then closes the connection. The adapter allows one second to connect and read. Oversized sessions or a stalled connection can prevent inspection. The musician can still type `status` locally. The callback adds only the rendered scene and transpose to its existing fixed-size meter record.

The [recording test](pipewire-baseline.md#read-only-mcp-during-playback) exercises client loss and revocation. It uses a test client without sending session data to any AI provider.

## Development order

1. **Shared control API.** Define a versioned Rust snapshot on the control thread. Add a live `status` command for JSON and use the same readings for `meters`. Distinguish requested mix settings from measured audio. Test silence, stale audio, disconnected MIDI, offline instruments, recall, Panic, independent outputs and privacy.
2. **Read-only MCP.** Provide a separate local process with a single `rindra_status` tool. Use [stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) between the assistant and that process. Give it a separate opt-in connection to one running player. Start with a private Linux socket. Verify discovery, tool results, rejected writes, slow readers and disconnect during a recorded performance. Test a Windows local transport separately.
3. **Approved mixer change.** Start with one existing instrument send to Monitor. Preview a bounded level reduction with local confirm, cancel, history and undo. Exercise concurrent fader changes, a scene switch, duplicate requests, assistant loss, Panic and unchanged Main. Expose a proposal tool only after these checks work locally.
4. **Sound editing and rack setup.** Continue the [isolated editor test](gui-comparison.md#the-plugin-editor-belongs-to-its-instrument) and prove live patch capture. Extend approved edits to keyboard assignments, layers, scenes and rack creation as the corresponding manual controls become available. Verify reopen and failure recovery.
5. **Broader assistance.** Add performance diagnostics, setlists and optional in-app chat, then consider voice control. Reuse the same API for future GUI, scripting or remote adapters. Evaluate each additional transport and permission separately.

## How to develop a control

For every new musician-facing control, document its units, valid range, read access, side effects and recovery behavior. Keep one implementation of validation and state changes for manual and assisted use. Default new operations to unavailable through MCP until intentionally exposed. Add tests for accepted and refused requests and check the observable result, including any audio impact.

Keep protocol parsing, approval, serialization, logs and I/O outside the device callback. Bound work and queue sizes. An unavailable model, full queue or disconnected client must leave playback and manual control working. Check the default build with assistance disabled as well as the opted-in path. Keep native platform results separate and update the handoff after each verified step.
