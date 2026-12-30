# Step 11 · MIDI notes, sustain and scene changes

[Product design](conception.md) · [Try the silent study](midi-engine.html) · [Splits and controllers](midi-routing.md) · [Audio workers](audio-engine.md)

## What happens if the pedal is already down?

**Agreed.** Give each layer a **Pedal on entry** setting. **Immediate** is the default. The player can choose **Next press** for individual layers. This choice applies to a layer that follows a pedal, including one shared from another keyboard. A layer set to ignore sustain continues to ignore it.

| While holding the pedal, change from piano to strings | Immediate | Next press |
|---|---|---|
| The piano chord is already ringing | It continues. | It continues. |
| Play G on strings and release the key | The strings sustain. | The strings start their normal release. |
| Lift the pedal | Both sounds can decay. | The old piano can decay. |
| Press the pedal again | Strings follow the pedal. | Strings now follow the pedal. |

No held chord is replayed when activating a layer. Previously sounding notes retain their original release destinations. A layer continuing unchanged across a switch keeps its pedal state.

[Try it](midi-engine.html). Start with **Release G4**, then **Lift Stage pedal**. Select **Next press** on Studio Strings to repeat the scene example. Try **Same note, two keyboards**, **Transpose a held note** and **Unplug a keyboard**, or build your own chord in **Free play**.

![The old piano chord follows the pedal. The new strings hold G4 and the second piano holds C4.](midi-engine.png)

The study uses two independent piano instances and two inputs on channel 1. It models key and sustain ownership. Actual sound, tails, MIDI hardware, thread timing and plugin behavior remain untested. The following implementation choices are proposals.

## Remember each press until its release

1. Give each connected input a session identity and a connection generation. Identify a physical press by that identity, incoming channel, original key and a local sequence number. Two keyboards can send the same note on the same channel.
2. On attack, apply the [split, velocity and transpose rules](midi-routing.md#routing-rules-to-validate). Evaluate each [velocity curve](velocity.md) from the original attack. Remember the destinations actually started, including worker generation, event bus, output channel, transposed pitch and any supported plugin note ID. A prepared layer skipped in Flexible mode gets no attack. A recovered layer waits for a fresh press.
3. On release, including a zero-velocity Note On, look up the original press. Send Note Off immediately to those destinations even when sustain is down. For plugins handling sustain, the pedal controls decay. Keep tracking the pedal recipients until pedal-up. Avoid holding back Note Off as a second sustain mechanism.
4. Keep distinct records for repeated attacks. A sustained C4 and a freshly held C4 can coexist. For overlapping MIDI 1.0 attacks with identical source, channel and pitch and no distinct identity, try pairing each release to the oldest unmatched press. This is a policy to test. Preserve empty entries for skipped or invalidated presses so their releases cannot steal newer notes. Count unmatched releases without guessing a destination.
5. Keep outgoing instances reachable through final releases and tails. Never direct an old note-off at a restarted worker. Discard stale events from an earlier input connection. A scene change, pitch shift or pedal remap cannot rewrite an old press.

The [MIDI 1.0 message summary](https://midi.org/summary-of-midi-1-0-messages) describes the source messages. VST3 exposes a [note identifier](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1NoteOnEvent.html). Verify that the selected host path and plugin honor it before relying on independent releases at the same pitch.

### Pedal ownership

- Remember the source pedal's physical state independently from the layers receiving it. For a switch pedal, [CC64 values 0–63 mean up and 64–127 mean down](https://midi.org/midi-1-0-control-change-messages). Preserve the raw value for future half-pedal support.
- On entry with **Immediate**, apply the current down state to a fresh destination before its first attack. With **Next press**, start a fresh destination pedal-up and wait for a real lift followed by another press. Repeated down messages alone cannot trigger it.
- On pedal-up, include every earlier destination that received the down state, even after a scene switch. A release must never cut off a physically held key. For a sustained or held instance reused by a route with conflicting pedal rules, preserve the old state and flag the conflict during setup.
- If two layers need contradictory pedal states on one plugin channel, use proven independent channels or separate instances. Offer a shared pedal only when the player chooses it. Check actual CC64 mapping, repeated notes and pedal-up by ear with the target plugin.

## Input to audio timing

| Component | First candidate | Limits to check |
|---|---|---|
| MIDI input | [midir 0.11.2](https://docs.rs/crate/midir/0.11.2) · MIT · ALSA on Debian, WinMM on Windows 11 | The library documents no portable port-change callback. Test removal detection, duplicate names, numbering changes and return after sleep. Keep Windows MIDI Services optional. |
| Platform fallback | [alsa 0.12.2](https://docs.rs/crate/alsa/0.12.2) · MIT or Apache-2.0 · Linux sequencer access | Add a native device watcher only where the portable approach fails rehearsal checks. Keep device events behind the same adapter on Windows. |
| Input queues | [rtrb 0.4.1](https://docs.rs/rtrb/latest/rtrb/) · MIT or Apache-2.0 · one fixed queue per producer | A full queue rejects writes. Count and handle every rejection. Test [ringbuf 0.6.0](https://docs.rs/crate/ringbuf/0.6.0) as an alternative if batch access helps. For ordered events disable overwrite behavior. |

Use the same routing engine on both platforms. Only device access and clock conversion depend on the system.

1. **Capture.** Each input callback copies short events into its own preallocated queue. Keep device discovery, logging, message formatting and plugin calls out of the callback. The [midir timestamp](https://docs.rs/midir/latest/midir/struct.MidiInput.html#method.connect) has an unspecified origin per connection. Map each to the audio timeline using a common monotonic clock. Recheck on reconnect. Never compare unadjusted timestamps across keyboards.
2. **Order.** Merge a bounded number of events in audio time order. Preserve source order on ties. Use a stable input order for equal times across devices. A Next Scene button requests one switch per press. Commit prepared routes at the next available block boundary. Attacks before that boundary keep the old routing. Attacks on the boundary use the new routing. Releases always consult their original record.
3. **Deliver.** For a block beginning at sample S with N frames, use offsets 0 through N−1 for [VST3 events](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1Event.html). A timestamp of S+N belongs to the next block. Keep future events pending. Send late releases at the earliest available offset, count lateness and discard invalid worker generations. Keep event timing tied to the [worker's requested interval](audio-engine.md#the-timing-proposal).
4. **Handle bursts.** Preserve note pairs, pedal edges and discrete commands in order. Coalesce only replaceable continuous mixer targets such as successive volume changes for the same fader between ordered events. Reserve release capacity. If ordering or release delivery is lost, flag the affected input or worker through a separate reset signal, suppress stale audio and reconcile before accepting fresh attacks. Never silently drop a release or wait indefinitely for space.

## Disconnect and Panic

Check ports off the audio and UI threads. A lack of incoming notes alone cannot establish disconnection. On confirmed loss, release that input's keys and the pedals it owns, including any shared pedal on another keyboard. Keep unrelated keys held. Preserve the named assignment and confirm a replacement if identity is ambiguous. A port number alone is insufficient. Reconnection starts with fresh events.

**Panic** clears all current and retiring destinations, pending attacks, sustain state and buffered audio from previous generations. Silence the mixer paths immediately and reset workers through a path independent of the normal event queue. Keep an unresponsive worker muted. Retain scenes, transpose and output assignments. The CLI supports [learning a physical Panic button](midi-learn.md#learning-a-panic-button).

The [MIDI callback](../src/midi/buttons.rs) and console increment the same atomic counter. The [player](../src/audio/play/mod.rs) reads it once per audio block after taking any scene request. Several presses before that check need only one reset. A reset clears the sine voices, invalidates worker tickets and discards notes and pedal events through the block boundary. The private console return continues. A full event queue or an outstanding scene reply cannot delay the signal.

Scene presses and console scene commands carry the counter value observed at submission. Panic invalidates older queued presses. A switch already submitted to the audio thread gets a cancellation reply if it predates the reset. Its starting pitch and Main levels never apply. A scene already playing stays selected. Fresh requests can switch normally. [Player tests](../src/audio/play/tests/buttons/panic.rs) cover both queues, an offline worker, a held chord, retiring voices and separate stereo pairs.

## Rehearsal checks

| Action | Expected result |
|---|---|
| Hold C4 on both keyboards on channel 1. Release the first. | Only the first piano releases. Repeat with one unplugged and the second still playing. |
| Hold C4, transpose by +2 and play C4 on the second keyboard. | The first release reaches C4. The new D4 stays held. |
| Set live transpose to +4, hold C4, switch scenes and release. Return to the original scene and play C4 again. | Release reaches the original E4. With a starting transpose of 0 the new note is C4 by default. Enabling [live transpose recall](project-storage.md#scene-recall-during-a-show) for that scene makes it E4 for this show only. |
| Sustain piano, switch to strings, replay G4 and lift the pedal. Repeat with each entry option. | The table above holds. Repeated down messages cannot bypass Next press. |
| Play C4 three times with sustain down and hold the last attack. Lift the pedal. | Earlier notes can decay while the last C4 stays held. Verify real plugin behavior independently. |
| At a 128-frame boundary, send attacks at offsets 127 and 128 around a prepared scene change. Move a mapped fader rapidly during the switch. | Old route at 127, new route at offset 0 of the next block. All releases reach the intended sounds. Repeat with variable callbacks and a smaller test queue to force overflow. |
| Interrupt a worker, recover it and press Panic while old notes are retiring. | No replayed attacks, stale blocks or stuck notes. Independent paths keep working until the global Panic. |

Use the [test record](test-run.md) for both operating systems. Measure queue peaks, late events, dropped attacks, unmatched releases, forced resets and device-loss detection time. No timing or reliability claims follow from the silent study.
