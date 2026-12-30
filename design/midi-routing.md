# Step 05 · MIDI routing and controls

[Back to the design](conception.md) · [Try the silent keyboard study](midi-routing.html)

## Agreed behavior

- **Sustain sharing is optional.** Let the musician choose which instruments receive each pedal, including instruments played on another keyboard.
- **Pedal on entry is per layer.** Follow an already held pedal immediately by default. **Next press** waits for the pedal to come up and go down again. Either choice preserves the old sound's pedal release.
- **External MIDI control.** One physical control can drive several parameters. Each target can have its own range and direction.
- **Global transpose by default.** Each instrument can follow the global setting, bypass it or use its own transpose.
- **Scene recall.** By default the scene remembers Main faders and returns to its configured starting transpose. Either choice can be changed per scene. Instruments set to Off or Custom keep their own pitch rules. [Try the difference between Live and Settings](project-recovery.html#edit).

[Try these controls](midi-routing.html#controllers) in the silent mockup. [Compare the two pedal choices](midi-engine.html) in the held-note study.

![Example of shared sustain and instrument transpose](midi-controls.png)

### Proposed details

In the example, set Tonewheel B3 to the Stage 88 pedal. Pressing that pedal now reaches the organ on Upper 61 as well as piano and strings on Stage 88. Electric Bass stays independent. Choosing Off excludes a layer from sustain.

The simulated external knob sends CC 21. From minimum to maximum it moves Concert Grand from −3 to −18 dB and Studio Strings from −24 to −3 dB. The monitor sends remain unchanged. These ranges are examples.

| Instrument mode | Played C4 with global +2 | Played C4 with global +5 |
|---|---|---|
| Global (default) | D4 | F4 |
| Off | C4 | C4 |
| Custom −12 | C3 | C3 |

### Shared sustain in the CLI

The [player](../README.md#share-a-sustain-pedal) routes notes and sustain separately. Each layer follows its own input by default. Select another input with `--pedal N` or disable sustain with `--pedal off`. Input positions start at 1. A dedicated pedal controller can take one position. The pedal always acts on the same channel number as the notes.

When a worker rejoins or a layer enters a scene, `--pedal-entry immediate` applies an already held pedal before the first fresh attack. With `--pedal-entry next`, repeated down values leave the new worker pedal-up until the player lifts the pedal and presses it again. The [player](../src/audio/play/sustain.rs) uses the [core's existing pedal rules](midi-engine.md#pedal-ownership). A [rack snapshot](project-storage.md#implemented-rack-snapshots) keeps the assignment and entry mode. Held keys and pedal state stay local to the performance.

[Worker tests](../src/audio/play/tests.rs) exercise channel separation, held keys and input loss. The [recorded test](live-vst3.md#shared-sustain-after-retry) compares the two keyboards’ pedals after worker replacement. Verify CC64 support in each actual plugin and patch.

### Implemented transpose in the CLI

The [player](../README.md#transpose-individual-layers) follows the table above. A fixed shift replaces the global value. Physical splits stay in place. Only new notes follow a changed global value. Releases still address the notes originally sent. Both the global command and fixed layer settings accept whole semitones from −48 through 48. The ranges in the interactive study are illustrative.

The [saved rack](project-storage.md#implemented-rack-snapshots) keeps each layer’s choice. Opening uses the [starting transpose](../README.md#configure-scene-recall) for scene 1. An explicit per-scene setting, including zero, overrides the global start. On a successful switch the player takes the outgoing shift at the audio block boundary, remembers it if enabled and applies the incoming scene’s remembered or configured shift to fresh attacks. Choosing the current scene or an unavailable destination preserves the live shift. The [worker tests](../src/audio/play/tests.rs) check the MIDI pitches and the [recording](live-vst3.md#per-layer-transpose-and-tuning) checks the resulting intervals through recovery.

### Switching prepared scenes in the player

Each [`--scene`](../README.md#switch-scenes) selects a subset of the rack. The [player](../src/audio/play/mod.rs) prepares all channel routes before opening the stream and sends the [core](../crates/rindra-core/src/engine.rs) a scene command at a block boundary. The new selection governs even an attack at offset zero. All healthy workers continue to render, including release tails from layers outside the selection.

The player checks keyboard and worker availability at the boundary. If at least one selected instrument is ready, the player reports any skipped instruments. If none are ready, the previous scene, transpose and pending Learn stay in place. An entirely offline opening scene can start after a successful retry. The [simulated workers](../src/audio/play/tests/scenes.rs) check repeated keys, held sustain, shared layers and failures between the command and the next block. The [recording](live-vst3.md#switching-prepared-scenes) checks the resulting sound.

## Playing and editing

The first instrument listens to the connected keyboard over its entire range. When several keyboards are present, use the one the musician selects. Give each input a memorable name. A replacement keyboard can take over that name across scenes after the musician confirms the substitution.

Each instrument row starts with one input. Select **Add input** to play the same instrument from a second keyboard. Select the same keyboard on several rows to layer instruments. For a split, choose **Learn range** and play the lowest and highest notes. A diagram above the keyboard shows overlaps. These are proposed controls for the Rack.

### Example scene

Both keyboards can send on channel 1. The selected device distinguishes them. We display note 60 as C4. The ranges include both ends.

| Input | Played keys | Attack velocity | Destination | Sustain |
|---|---|---|---|---|
| Stage 88 | A0–B2 | 1–127 | Electric Bass | Ignore |
| Stage 88 | C3–C8 | 1–127 | Concert Grand | Stage 88 pedal |
| Stage 88 | C4–C8 | 80–127 | Studio Strings | Stage 88 pedal |
| Upper 61 | C2–C7 | 1–127 | Tonewheel B3 | Ignore |

Playing B2 at any strength triggers bass. C3 always triggers just piano. A soft C4 on Stage 88 plays piano, while a stronger C4 adds strings. The same C4 on Upper 61 plays organ. The piano continues at its normal response when strings enter.

![Stage 88 playing C4 at velocity 90](midi-routing.png)

### Two ways to bring in the strings

- **Immediate** sends the original velocity from 80 onward.
- **Gradual** maps incoming velocities 80–110 to outgoing velocities 1–110, then passes higher velocities through unchanged. Each note gets its own value. This leaves the instrument's main and headphone faders alone.

These numbers use the linear curve. [Edit the range and curve in the Rack](rindra.html#velocity) and see [how the layer settings combine](velocity.md). The Rack example also includes a pad. A plugin's response to velocity can change timbre as well as level. New layers start with Immediate entry. Check the blend by ear with the actual library.

## Routing rules to validate

1. Match the device and channel. Treat a note-on with zero velocity as a release. Check played key and attack velocity against each enabled route before applying its transpose or curve. Omit pitches outside the MIDI note range.
2. Deliver the attack to every matching destination. Remember the actual instrument, channel and transposed note for each source key press. On release, use those saved destinations even after scene, split or velocity settings change.
3. A sustain pedal follows its keyboard by default. Allow individual layers to ignore it or select a different pedal. Pedal-up must reach old sustained layers after a scene change. Keep bass and organ independent in this example.
4. When two keyboards share a plugin, overlapping pitches and independent pedals may require separate destination channels or instances. Surface that choice explicitly if the plugin cannot isolate them. Never assume every plugin keeps two controllers independent on one channel.
5. On disconnect, clean up only the lost input's held notes and pedals where the destinations allow it. Keep a global Panic action available. Test a reconnect while a second keyboard is playing.

## MIDI scene buttons in the CLI

The [player](../README.md#switch-scenes-with-midi-buttons) accepts momentary CCs for Next, Previous and direct scene numbers. Each matching input, channel and CC has its own down state. A value of at least 64 triggers once, and a value below 64 rearms the button. Sustain keeps CC 64. Buttons can be [learned during playback](../README.md#learn-a-scene-button), assigned at launch or [loaded with the rack](project-storage.md#implemented-rack-snapshots). They remain active during [Main fader Learn](midi-learn.md#midi-learn-during-playback).

Each open [MIDI input](../src/midi/buttons.rs) has a separate queue for eight scene presses. [Panic](midi-engine.md#disconnect-and-panic) bypasses this queue and cancels earlier pending switches. The control thread takes the oldest available press, using input order to break ties. Overflow discards the waiting presses on that input and reports the loss. Release and press again to continue. Notes, sustain, fader motion and buttons on other inputs have their own queues.

The [control thread](../src/audio/play/mix/controls.rs) waits for the audio thread's reply before resolving another press. Next and Previous move one step from the confirmed selection and stop at the ends. They never skip an unavailable scene. If the controller disconnects before the switch reaches the audio block, the request is rejected and queued presses from that input are ignored. [Simulations](../src/audio/play/tests/buttons.rs) check a held chord, a pending second press, rejection, disconnect and Learn. [Recordings](live-vst3.md#midi-scene-buttons) check the sound before and after switching.

## MIDI Learn

[Assign a controller](midi-learn.html#learn) · [Compare fader behavior after a scene change](midi-learn.html#pickup) · [Step 16 design](midi-learn.md)

**Agreed default.** Use Pickup. A high physical fader must reach the recalled position before moving its target. Linked targets follow their own markers.

Choose a control, select **MIDI Learn**, then move the physical control. Preview the device, channel and message and show existing assignments. Offer **Add target** or **Replace**. Flag accidental duplicates of the same target before saving. Start with volume, layer enable, previous/next scene, direct scene selection and headphone level.

A switch pedal bound to Next advances once on press. Releasing it does nothing. A command assigned to Rindra should be consumed by default so it cannot also trigger a note or a plugin preset change. Keep the sustain and scene pedals separate unless the musician explicitly changes the assignments.

## Review

The study illustrates single attacks, keyboard splits, velocity response, pedal routing, a linked knob and transpose. [Step 11](midi-engine.md) covers note ownership and disconnection. Physical MIDI Learn, held notes, shared-device conflicts and disconnection behavior still require hardware and plugin tests.
