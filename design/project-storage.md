# Step 13 · Saving and recovering a performance

[Product design](conception.md) · [Try the silent walkthrough](project-recovery.html) · [Moving projects](platforms.md#moving-projects) · [Rehearsal tests](performance.md)

**Proposal for review, 18 December 2026.** Save a whole show in one file such as **Sunday Session.rindra**. Keep unsaved work, previous versions and physical device settings separately on each computer. A musician should be able to rehearse on Debian, copy the saved show to Windows 11 and see exactly which sounds and outputs still need attention.

## Implemented rack snapshots

The [command-line preview](../README.md#save-and-reopen-a-rack) implements one ordered rack with a portable mixer and [prepared scenes](../README.md#switch-scenes). The remaining show, revision history, drafts and scene editing features below are proposals.

- The [worker](../crates/rindra-worker/src/live.rs) imports an optional VST3 preset and captures the prepared patch on its main thread before receiving keyboard events. Restored workers use the original saved state. The preview has no patch edits during playback. The worker protocol limits each state frame to 16 MiB. A preset file is subject to the same size limit.
- The [writer](../src/audio/play/rack.rs) uses bundled SQLite with application ID RNDR, schemas 7–11 and a versioned vst3-host 0.12.0 state encoding. A SHA-256 checksum covers the ordered JSON manifest. Each layer records the class, capture time, input position, key and velocity limits and SHA-256 of its binary patch. Identical state is stored once. Each layer still gets a separate worker.
- The manifest's [mix](../src/audio/play/mix.rs) records bus names and roles, master levels, sends and mutes. The reader validates routing before plugin discovery. For schema 1 it copies each layer's gain to separate Main and Monitor sends in memory. This preserves the Main level and avoids raising the volume when Monitor is first selected. Saving creates a new schema 7 file for a rack without an explicit scene list, recall settings or buttons. Schemas 1–7 play all prepared instruments together by default.
- Schemas 3–11 require an inclusive [physical key range](../README.md#split-a-keyboard) on every layer. The reader rejects missing, reversed or out-of-bounds limits. Schemas 1 and 2 open with keys 0–127 and keep their velocity limits. A layer keeps its ranges when its plugin is offline, even if another layer uses the same patch.
- Schemas 4–11 require a [transpose setting](../README.md#transpose-individual-layers) on every layer. The manifest records `global`, `off` or a signed semitone count as text, including `+0` for a fixed zero. The same parser checks startup options and saved values. Schemas 1–3 default to Global. Each layer keeps its own choice even if another layer shares the same patch.
- Schemas 5–11 require a [velocity response](../README.md#shape-velocity-per-layer) on each layer. The `response` object holds a `curve` such as `"soft"` or `{"fixed":96}` and an optional `ramp_end`. The reader checks these settings against the layer's velocity range. Playback prepares the lookup table from these values. Schemas 1–4 use immediate linear response.
- Schemas 6–11 require a [sustain assignment](../README.md#share-a-sustain-pedal) per layer. The `sustain` object stores a `source` of `"own"`, `"off"` or a zero-based rack input such as `{"input":0}`, and an `entry` of `"immediate"` or `"next"`. Off cannot wait for the next press. An input used only for sustain counts toward the ordered list of up to eight MIDI inputs. Schemas 1–5 follow the layer's own input immediately.
- Schemas 7–11 require a [Main fader assignment](../README.md#control-main-with-a-midi-fader) per layer. The `main_fader` field is `"off"` or a `pickup` object with zero-based `input`, one-based `channel`, `cc`, `from_db` and `to_db`. A controller can occupy an input without playing notes. Each assigned layer needs a direct Main send. Its level stays in the mix, including when outside the fader range. Schemas 1–6 open with assignments off.
- Schema 8 adds an ordered `mix.scenes` list for explicit scenes. Each scene contains one or more unique zero-based instrument indices and each member's direct Main level and mute, or `null` for no direct send. The [reader](../src/audio/play/mix/scenes.rs) checks membership, send availability, gain range and agreement between scene 1 and the opening mix before plugin discovery. A scene references the same prepared layer wherever it appears.
- Schema 9 adds [recall settings](../src/audio/play/mix/settings.rs). `mix.settings` holds `global_start` and one entry in `scenes` per scene, including a single entry when the whole rack plays together without an explicit list. Each entry requires `remember_main`, `remember_transpose` and `start`. The start is `"global"` or a fixed shift such as `{"fixed":0}`. All configured shifts must be whole semitones from −48 to 48. Schemas 1–8 use global zero, Main recall on and live transpose recall off.
- Schema 10 adds a nonempty `mix.scene_buttons` array of [momentary CC assignments](../src/audio/play/mix/buttons.rs). For example, `{"source":{"input":1,"channel":16,"cc":82},"action":{"select":2}}` selects scene 3 from the second input. Input and scene indices start at zero in the manifest. Channels start at 1. The other actions are `"next"` and `"previous"`. A rack can still omit the explicit scene list or recall settings. Schemas 1–9 open without buttons.
- Schema 11 adds a nonempty `mix.panic_buttons` array of [Panic sources](../README.md#assign-a-panic-button). For example, `{"input":1,"channel":16,"cc":83}` uses the second rack input. This can be the only assignment on a dedicated controller. Scene buttons, explicit scenes and settings remain optional. Schemas 1–10 have no Panic assignments. Clearing the last Panic button returns the next save to schema 7–10 according to the remaining features.
- The [reader](../src/audio/play/rack.rs) rejects [invalid sources, unknown destinations, duplicate button sources and conflicts with Main faders](../src/audio/play/rack/tests/buttons.rs). A dedicated button controller occupies an ordinary input position. Physical button states and pending presses stay local to the running player.
- [Saving](../src/audio/play/rack/tests/recall.rs) includes the current scene's Main edits even when recall is off. Other scenes keep remembered levels when enabled and the last saved levels otherwise. The writer prepares a copy for scene 1, using each instrument's first appearance for its initial Main send. The selected number, remembered pitch and current live shift stay out of the file.
- The control thread updates the saved levels after verification and publication. It waits for any outstanding scene reply before accepting the new levels. A failed save leaves the previous levels intact. Later edits keep their live values. Wait for **Saved rack** before leaving a scene with Main recall off to be sure the new levels are available on return.
- [MIDI Learn](midi-learn.md#midi-learn-during-playback) updates faders, [scene buttons](midi-learn.md#learning-a-scene-button) and [Panic buttons](midi-learn.md#learning-a-panic-button) only on confirmation. A [save during review](../src/audio/play/rack/tests/buttons.rs) preserves the old assignments, even if the player confirms before the background writer finishes. A spare `--controller N` input becomes part of the ordered rack inputs when assigned. Remapping the last target from a trailing controller releases that input position in future saves. The player rejects changes that would leave gaps. Unconfirmed candidates, positions, markers and Pickup state stay out of the file.
- A save includes all mixer changes accepted before the command, even if the next audio block has yet to start. Later edits and rejected commands leave that snapshot unchanged. A [console return](../README.md#monitor-the-console-return) send saves its monitor, gain and mute. Input IDs, input pairs and output assignments stay out of the file. Each launch starts with capture off unless the player supplies `--return`.
- The manifest limit is 1 MiB and the layer limit is 16. Saving takes the prepared snapshots on a background thread, commits one transaction with synchronous EXTRA, closes the temporary database and reads it back. Only a verified copy can be published under a new filename. Checksums detect damage. They do not authenticate the author.
- Opening validates the file before plugin discovery. Local search roots supply executable paths. Exact class ID, vendor and version matches are required. Offline instances retain their original state. A fresh, uncaptured layer blocks saving. Audio devices and keyboard IDs are chosen on each launch. Temporary transpose, held notes and pedal state stay out of the manifest.

The [recorded tests](live-vst3.md#rack-and-recovery-tests) cover a new player reopening a rack and replacing one worker. Additional tests cover no-clobber publication, rollback on incomplete captures, duplicate patch storage, missing and corrupt data, unsupported schemas and ambiguous matches. Physical power loss, large libraries, live editor updates and Windows round trips remain untested.

## What the musician sees

[Try the four examples](project-recovery.html). Each starts independently. The preview uses sample data in memory and never opens or saves real projects.

| Example | Try this | Expected result |
|---|---|---|
| [Session edits](project-recovery.html#edit) | Switch to Piano & Bass and back. Then choose **Revert Scene**. | On return the strings stay at −4 dB and live transpose resets from +2 to 0. Revert restores −9 dB and leaves the shared Warm piano and −13 dB headphone send alone. |
| [Crash recovery](project-recovery.html#crash) | Check **Start with Studio Strings offline** and recover the draft. | The 19:47 fader edits return. The last complete Kontakt patch is from 19:40. The original file remains at revision 7. |
| [Backups](project-recovery.html#history) | Pin the soundcheck version, inspect a damaged backup and open a valid one as a copy. | A bad snapshot cannot overwrite the show. Earlier versions can be auditioned separately. |
| [Windows transfer](project-recovery.html#transfer) | Confirm the example hardware profile, start two layers and save the Windows copy. Simulate locating the library. | All three layers are saved. Recovered strings stay silent until **Apply ready layers** and join on fresh notes only. |

![Recovery compares saved and draft levels and identifies a Kontakt edit that could not be recovered.](project-recovery.png)

## Scene recall during a show

The [CLI](../README.md#configure-scene-recall) implements the two recall preferences and starting pitch. The desktop settings view remains a proposal.

**Agreed.** Each scene has two independent preferences in **Scene settings**. Apply them when leaving a scene for a different one, whether the player uses the setlist, Free Play or a MIDI controller. Returning to the same scene from another song uses that scene's choices. Changing views leaves the current performance untouched.

| Remember on return | Default | On | Off |
|---|---|---|---|
| Main faders | On | Recall the last instrument levels used in this scene during the show. | Recall the scene's saved levels. |
| Live transpose | Off | Recall this scene's temporary pitch shift for the rest of this show. | Recall the starting transpose selected in Settings. |

The new scene always uses its own values. Main and headphone masters, monitor sends and the console return keep their existing independent behavior. Held notes keep the pitches they started with. Only new attacks use the incoming transpose.

**Saving transpose.** The proposed **Scene settings → Starting transpose** control follows the configured global value by default. An explicit setting can give a scene its own starting shift. **Save project** stores this configuration and the two recall choices. The Live control changes only the current performance. Saving a fader, recording a recovery draft, exporting a copy or reopening the show must never make a live shift the starting pitch. A live shift alone does not mark the project as edited.

**Try it.** Open [Session edits](project-recovery.html#edit). Enable **Live transpose** in Piano & Strings and switch away and back. The +2 shift now returns. Choose **Save project** and **Reopen saved**. The starting value is still 0. Set **Starting transpose** to +3 in Settings, change the live control to +5 and save again. Reopening starts at +3.

![Scene-specific fader and transpose choices, with the temporary transpose separate from the starting value](scene-recall.png)

### Save and revert

- **Agreed.** Keep a recoverable working copy. **Save project** updates the permanent show. **Revert Scene** restores only the saved scene, leaving monitor sends and shared plugin state alone.
- **Faders.** A remembered fader level becomes permanent with **Save project**. When recall is off, save an intentional level change before leaving the scene to keep it. A scene switch by itself never writes a permanent save.
- **Save project** covers every edited scene, the setlist, project controls, instrument states and mix settings. Show a short summary of changes outside the current scene. An edit that arrives during a save stays marked as unsaved.
- **Revert Scene** restores the scene's saved references, levels, routes, recall choices and starting transpose. Clear that scene's temporary shift. If an original instrument is unavailable, keep the reference and flag it. If the layer points to a shared piano whose patch was changed, reverting the scene still uses that shared piano. Offer **Duplicate sound for this scene** before editing it independently. Prepare the additional instance only when resources allow.
- **Save as copy** gives a rehearsal variation or recovered show its own project identity. Keep the source and its recovery history untouched. On close, offer Save, Keep draft, Discard unsaved edits or Cancel. Never dismiss a recoverable draft because a plugin failed to open.

## What travels with a project

| Scope | Contents |
|---|---|
| Portable performance | Named keyboard roles, songs, ordered references to scenes, Free Play scenes, configured global and scene starting transpose, scene recall choices, [controller mappings and scene overrides](midi-learn.md#proposed-rules-for-the-application), per-layer overrides, key ranges, velocity curves, pedal source and [pedal on entry](midi-engine.md), pan, mute and level. |
| Shared rack and presets | Stable instance IDs, format, plugin class ID, vendor, tested version, patch label, captured state bytes and capture status. Multiple scenes can reference one instance. Two independently prepared presets have separate instance IDs, even when the plugin is the same. |
| Portable mixer | Logical inputs, instruments, [effect chains and proposed scene sends](mixer-effects.md#controls-and-scene-changes), buses, Main and monitor sends, headphone mix settings and the monitor-only return rule. Keep mixer relationships independent of hardware channel numbers. |
| Local hardware profile | Actual MIDI ports, audio devices, drivers, rate, buffer, channel assignments, hardware trim and startup output limits. Keep plugin locations, bridge configuration and library lookup hints local. Check output levels before enabling unfamiliar hardware. |
| Local working data | Drafts, backup history, pins, diagnostic results and plugin scan cache. Remember a suspected failing worker for recovery. Exclude session-only load reductions from the saved arrangement. |
| Never replay on open | Temporary live transpose, physical fader positions, Scale starting points, pickup state, unfinished MIDI Learn captures, pressed keys, sustain-down state, pending MIDI, buffered audio, stale worker messages or a previous Live output enable. Start with fresh input and confirm affected outputs after recovery or transfer. |

Rindra should never gather plugin installers, binaries, sample libraries or activation credentials into a project. Plugin state is opaque and can contain paths or vendor-specific data. A transfer cannot promise that those bytes are portable or free of personal information. Show a dependency list before sharing a copy.

## Preserving a sound

A display name such as Studio Strings cannot recreate a Kontakt patch. The [VST3 component](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IComponent.html) and [edit controller](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html) have state interfaces. The candidate [vst3-host 0.12.0 state API](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/plugin.rs#L2833-L2874) packages those streams in a host-specific envelope and distinguishes project recall from preset import.

1. Check the worker generation during capture. Save the plugin identity, state encoding and version, byte length, checksum and capture time with each successful capture. Give the storage reader a versioned decoder so replacing a hosting library does not strand old projects.
2. Ask the instrument worker to capture state on its main thread. Keep serialization and disk access away from the audio callback. Prefer capture after editing, during preparation or when safe. Defer calls that might interrupt a live sound. Display **Plugin edits pending** while a reliable capture is unavailable.
3. If a changed worker hangs, refuses to save or restarts, reject incomplete or late responses. Keep its last valid state and clearly identify its age. Offer Retry, Cancel or **Save with previous patch**. Without any prior state, offer an explicitly marked unresolved entry. Never report the missing edit as saved. An unchanged missing layer retains its original bytes, even when Flexible mode only plays the others.
4. On open, verify identity, encoding and data before restoring. The [candidate's restore path](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/internal/plugin_impl.rs#L4622-L4652) may stop processing and deactivate an instance. Prepare an inactive worker separately before changing live routes. If memory is tight, defer the change until a break. Check state, samples, editor and sound before marking a patch ready.

## Drafts, automatic backups and recovery

**Suggested defaults to test.** Write a local recovery draft about two seconds after editing stops, or at most every 30 seconds during continuous edits when storage is healthy. Coalesce fader movements. Keep the last two complete drafts and the ten most recent unpinned saved revisions per project. Allow the musician to pin a rehearsed version and see disk usage. Evaluate these defaults with real plugin state sizes.

- A draft records its project ID, source file identity, base revision ID and edit sequence. Store a self-contained recoverable set of references and state, retaining earlier verified plugin captures when needed. Include never-saved projects. Show the last successful draft time and any uncaptured plugin edits separately.
- Before replacing a saved revision, create and check a separate local snapshot of that revision. If the backup fails, preserve the existing file and offer Retry or Save as copy elsewhere. Prune only after a successful save and validation. Keep pins and the latest good copy. Local backups protect against mistakes, but a failed disk can take them with it. Offer an explicit copy to a second device.
- On restart, compare the draft's base and edit sequence with the committed revision. A crash after committing but before clearing the draft must not resurrect already saved edits. When both versions diverged, let the musician inspect each as a separate copy. Never decide by timestamps alone.
- Offer **Open saved**, **Recover draft** and an option to skip the suspected instrument. Start with silent outputs, retain the original bytes and use a fresh worker generation. Opening a backup or draft never overwrites the original. Keep missing or offline instruments visible. A crash of one worker during a song follows the [live recovery rules](audio-engine.md#recovery-rules-to-test).

## File format and write sequence

**First candidate.** Use [SQLite as an application file format](https://sqlite.org/appfileformat.html) with the MIT-licensed [rusqlite 0.44.0](https://docs.rs/crate/rusqlite/0.44.0) adapter. SQLite can commit linked edits and binary state together in one portable document. JSON or TOML would be readable for settings, but a folder of separate state files needs its own consistency and transfer rules. A ZIP bundle would add repacking work on frequent saves. Keep the project model independent of the storage adapter.

| Records | Required relationship |
|---|---|
| Project and revision | File signature, schema version, stable project ID, unique revision ID, parent revision ID, display number and last saved edit sequence. |
| Songs, setlist entries, scenes and layers | Preserve order and references. A repeated scene remains one editable scene. Give an independent duplicate a new ID. |
| Instrument instances and state | Layers reference instances. Store immutable state bytes once per identical capture with a verified checksum. Never merge independently playable instances because their bytes match. |
| Routes, controls and mixes | Validate source and destination IDs, channel layouts and ranges. Reject any direct or indirect route from the console return to Main. |

1. Capture a consistent edit sequence and the required worker state before opening the write transaction. Use one background writer. A shared sound is captured once for everyone referencing it. Keep the project usable while storage is busy.
2. Check that the current file still has the expected project and revision IDs. Take the verified backup, then recheck the revision inside the write transaction. Refuse to overwrite conflicting changes. Commit the new revision, references and state together. Use foreign keys and test rollback journal mode with [synchronous EXTRA](https://www.sqlite.org/pragma.html#pragma_synchronous).
3. Mark only the committed edit sequence as saved. If a commit fails, preserve working edits and verify the on-disk revision before retrying. A storage-full condition may also prevent drafts. Report that explicitly. Check database structure, foreign keys, application invariants and state checksums on recovery. Quarantine an invalid snapshot without discarding other copies.
4. Use the [SQLite backup API](https://www.sqlite.org/backup.html) for a consistent snapshot. Close and reopen the copy for validation before publishing it. A working database can have [temporary journal files required for recovery](https://www.sqlite.org/howtocorrupt.html). Transfer a completed snapshot. Keep project editing local and avoid simultaneous writes through a network share.
5. Upgrade older formats in a new copy, verifying the converted relationships and state before offering it to the musician. Leave the original intact. Open an unsupported newer schema for inspection only where safe, with saving disabled.

## Debian to Windows and back

Use **Export saved copy** to create a verified snapshot of the last saved revision. If there are unsaved edits, offer to save first or explicitly export the previous revision. Transfer the closed file using the [local network or USB workflow](platforms.md#optional-local-network-testing). The Windows PC can be offline until needed.

On Windows, match installed plugins by format and class ID, compare versions and show any proposed alternate implementation. Confirm keyboard aliases and local outputs. Leave missing outputs silent. Keep the console return private. Restore and audition the actual patches. Two Kontakt instruments may need different libraries, so check them separately. Use Flexible mode for the available layers. Saving the partial session must preserve every unresolved entry.

An exported copy keeps its project and revision IDs for comparison. An explicit **Save as copy** creates an independent project. If Debian and Windows each edit revision 7, their two versions of revision 8 have different IDs. Preserve both and let the player choose which to open. Avoid automatically merging plugin state or using the latest clock time as the winner.

## Verification

**Completed in isolation on Debian.** A disposable Python test used SQLite 3.46.1 with a small example database, a 1 MiB synthetic state shared by two layers and a separate missing-instrument record. An abrupt writer exit before commit recovered revision 7. An exit after commit recovered revision 8. Limiting database pages produced a simulated storage-full error and preserved revision 8. A backup reopened independently. Database checks, references, levels and expected bytes matched. The test used no real plugins, Rust application code or user project.

**Still to prove.** Repeat on Windows 11 with the actual Rust adapter, then with real presets and both native and bridged plugins. Test edit-during-save, an interrupted first save, stale drafts, failed backups, actual power interruption on disposable test media, corrupted state, migrations, conflicting copies, a missing Kontakt library and the full Debian → Windows → Debian round trip. Measure save time, peak memory, disk usage, worker delays and missed audio deadlines during the [rehearsal](performance.md#rehearsal-sequence). Record the results on the [test sheet](test-run.md).
