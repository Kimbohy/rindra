# Step 16 · MIDI Learn and scene changes

[Product design](conception.md) · [Try a scene change](midi-learn.html#pickup) · [Learn a control](midi-learn.html#learn) · [Scene recall](project-storage.md#scene-recall-during-a-show)

**Agreed.** Use **Pickup** by default. When the physical fader is higher than the recalled position, the mix holds its recalled level while the musician lowers the fader to the marker. Further movement controls the sound. Each linked target has its own marker. The preview applies this rule from below as well.

## Implemented in the player

The [CLI](../README.md#control-main-with-a-midi-fader) supports both [MIDI Learn](../README.md#learn-a-main-fader) and explicit assignments for direct instrument sends to Main. Type `mix` to see the source, last physical position, endpoints and status for each target. The [rack](project-storage.md#implemented-rack-snapshots) saves the assignment and accepted send level.

The [MIDI input](../src/midi/controls.rs) prepares one reusable queue of 256 positions per potential target on each input. Each assigned fader input, channel and CC combination gets one queue, shared by its linked targets. Outside Learn, unassigned controls are ignored. Notes and sustain keep a separate queue. The [control thread](../src/audio/play/mix/faders.rs) checks the controls before console commands on each poll, normally about every 5 ms. Every position reaches each target’s [Pickup](../crates/rindra-core/src/controls.rs) in order, including intermediate endpoint visits and skipped markers. Only the final changed gains for a linked control go to the mixer, together at a block boundary. The mixer ramps across one audio block.

If the mixer queue is busy, the control thread leaves the sweep queued until all linked edits fit. An overflow discards the incomplete sweep, holds the accepted levels and rearms Pickup for that control. Losing the input clears its physical position. An accepted numeric send edit recalculates only that target’s marker. A mute leaves Pickup active. Levels outside the assigned range stay unchanged and show a warning until a manual edit brings them back into range.

A [scene change](../README.md#switch-scenes) restores the incoming instruments' direct Main levels and mutes. [Main recall](../README.md#configure-scene-recall) uses the last levels from this show by default. Turning it off restores the saved levels on return. On confirmation from the audio thread the player cancels pending Learn and rearms every target at the latest known position. Queued movement from the previous scene updates positions without changing the recalled levels. A linked control moves only active targets, leaving tails of departing instruments alone. Selecting the same scene or an unavailable scene leaves Learn and Pickup unchanged. [Simulated scene changes](../src/audio/play/tests/scenes.rs) cover these cases.

The [simulated tests](../src/audio/play/tests/faders.rs) cover separate Main and Monitor pairs, linked targets, muted edits, controller loss and releases during overload. [Private PipeWire recordings](live-vst3.md#main-fader-pickup) measure Pickup and manual edits with a real VST3 instrument and virtual controllers.

### MIDI Learn during playback

The [player](../src/audio/play/mix/faders/learn.rs) arms one Main fader, [scene button](#learning-a-scene-button) or [Panic button](#learning-a-panic-button) at a time. `learn N` uses the instrument's current endpoints or −24 to 0 dB for a first mapping. The optional endpoints in `learn N FROM_DB TO_DB` accept the same fractional and reversed ranges as `--main-fader`. The player shows the target's current assignment, then previews the detected source and its existing links. `learn confirm` keeps the other targets. `learn replace` removes them only from that input, channel and CC. `learn cancel` drops the proposal. Each instrument can have one active assignment.

Fader Learn selects the first eligible CC across all inputs. The MIDI callbacks share one atomic value containing the capture generation, selected source and latest position. The first callback to claim it sets the source. Only that source can update its position until Learn ends. The callback never waits or allocates to do this. A 7-bit CC has no mode field, so the player assumes absolute positions. Sustain, channel mode messages and assigned buttons are excluded. A [scene button](midi-routing.md#midi-scene-buttons-in-the-cli) still requests its scene during fader Learn. A successful change cancels Learn, while an unavailable destination leaves it armed.

The control thread holds MIDI gain changes throughout capture and review. Queued positions carry a generation so a busy mixer or late callback cannot replay a captured sweep after cancellation. On exit the latest captured position takes precedence over older queued positions, even if the player cancels before the first poll. A moved control rearms Pickup from its last known position. An untouched control keeps its previous Pickup state. A lost candidate cancels the proposal. `mix` repeats the preview. A [save](project-storage.md#implemented-rack-snapshots) during Learn includes the previous assignments and any accepted console edits.

The [Learn tests](../src/audio/play/tests/learn.rs) check a held chord, pedal-up, input loss, linked and reversed targets, repeated reassignment, a busy mixer and cancellation. [Private recordings](live-vst3.md#learning-a-main-fader) check the level through review and cancellation.

### Learning a scene button

The [scene commands](../README.md#learn-a-scene-button) arm Next, Previous or a specific scene number. Only the first fresh press can claim the [shared Learn capture](../src/midi/controls.rs). The mode, capture generation, source and latest value share one atomic word. A single compare-and-exchange attempts to claim or update the selection. The MIDI callback never retries. The selected source stays reserved through review, including releases and repeated presses. Other scene buttons still work. Changing scenes cancels the draft.

The preview lists the current action or linked faders. For an occupied control the player requires `learn replace` to remove those assignments. Replacing a fader releases its queue and preserves the accepted Main levels. A cancelled or disconnected proposal keeps the previous assignments. Saving includes only confirmed mappings.

The [MIDI input](../src/midi/buttons.rs) tracks the down state for every eligible channel and CC, even when unassigned. Each input has a preallocated table of mapping revisions. Zero means unassigned. The control thread publishes the new revision before ending capture. Queued presses carry the revision observed at arrival, so an older press cannot trigger a replacement action. Confirming while held leaves the button down until a release arrives.

[Simulated workers](../src/audio/play/tests/buttons/learn.rs) cover held notes, sustain, changing scenes during review, collisions, input loss and gaps in the saved input order. The MIDI tests check all 16,384 pairs of values immediately before and after confirmation. [Private recordings](live-vst3.md#learning-scene-buttons) exercise the learned assignments after reopening.

### Learning a Panic button

[`learn panic`](../README.md#assign-a-panic-button) uses the same fresh press, preview and confirmation as scene Learn. It can replace a scene action or a control’s linked Main faders only with `learn replace`. The captured press is consumed. If the button stays down through confirmation, the musician must release it before the first reset. A release during review also counts.

An assigned Panic button always triggers [Panic](midi-engine.md#disconnect-and-panic), even while learning a different Panic button. It cannot become a candidate or displace the current one. The draft stays open. The MIDI revision table reserves its highest value for Panic. The callback sends a fresh press directly to the reset counter. Other assignments continue to use the existing queues. To reuse this CC for a different action, start with `--panic-cc off` or a replacement list that omits it.

The [MIDI tests](../src/midi/buttons.rs) cover all 16,384 adjacent pairs of CC values in each Learn mode. [Player tests](../src/audio/play/tests/buttons/panic.rs) check a held press through confirmation, live Panic during review and explicit conflict resolution. [Recordings](live-vst3.md#midi-panic-button) check silence and a fresh attack after reopening.

## A quieter chorus

The piano sits at −4 dB in Verse. The physical fader is at 106. Chorus recalls the piano at −18 dB. Switching scenes applies the recalled level immediately. The physical control stays where the player left it.

Open [the Chorus example](midi-learn.html#pickup). Lower **Stage 88 · Fader 1** from 106 to 33. The piano stays at −18 dB. At 32 the fader takes control without a level change. One step farther to 31 lowers the piano to −18.2 dB. The strings and headphone levels stay unchanged.

![The piano stays at −18 dB while the physical fader approaches the green marker at 32.](midi-pickup.png)

To compare the modes, select **Reset example**, choose the mode and switch to **Chorus**. Focus **Stage 88 · Fader 1** and press the left arrow once.

| After a scene change | Piano at 105 | Next movement |
|---|---|---|
| [Pickup](midi-learn.html#pickup) · agreed default | −18 dB | The fader waits for 32. Choose **Match 32**, then drag down to lower the piano. |
| [Scale](midi-learn.html#scale) | −18.1 dB | Movement starts from the recalled level. The rest of the physical travel covers the remaining level range in each direction. |
| [Jump](midi-learn.html#jump) | −4.2 dB | The level follows the physical position directly. A one-step movement here raises the piano by about 13.8 dB. |

With [Scale](midi-scale.png), a shorter remaining travel makes each step larger. From 106, the first step up to 107 raises the piano to −17.1 dB. Test that feel with the actual controller. The mode selector applies to the whole example. Per-control selection remains a proposal for the application.

**What the study does.** Main levels are remembered separately in Verse and Chorus. Moving an on-screen Main fader updates the starting point for its next hardware movement. In Pickup mode, colored markers show where to meet each target. **Match** simulates moving the physical fader, including its effects on other linked targets. The two headphone readings are fixed examples.

## Learn a control

1. Open [MIDI Learn](midi-learn.html) and choose **Learn** on Studio Strings. During Learn, moving a simulated fader identifies the source without changing the mix. **Send** repeats its current value.
2. Choose **Send** beside **Stage 88 · Fader 1** to keep its position at 106. Rindra identifies the keyboard, channel and controller number. The same CC 21 on Upper 61 is a different source. Check that the selected control already operates Concert Grand.
3. Choose **Whole show** or **This scene**. Set the output level at each end of the fader. Use **⇄** to reverse the direction. Here the strings go from 0 to −24 dB as the fader rises.
4. **Add target** keeps the piano assignment and adds strings. **Replace** removes the piano assignment for that source in the selected scope. **Cancel** or Escape leaves the assignments and mix unchanged. Changing scenes also cancels an unfinished assignment.
5. In Verse, move from 106 to 90. The piano falls from −4 to −7 dB. The reversed strings stay at −14 dB until 74. Continue down past 74 to raise the strings while lowering the piano.

![The player assigns the existing piano fader to strings in the opposite direction.](midi-learn.png)

With Pickup, the two instruments can reach their markers at different times. Show a distinct marker and status for each one. The [other knob example](midi-routing.html#controllers) demonstrates a pair that already moves together.

## Proposed rules for the application

- **Identity.** Match the project's keyboard role, channel, message type and controller number. Resolve the physical device through the local profile. On reconnect, discard the old position. The first fresh value establishes where the control is for Pickup and Scale. Never treat an unknown position as zero.
- **Scope.** Use one active absolute source per target in this first design. A single source can have many targets. Resolve overrides per target. An unassigned scene override explicitly blocks the show mapping. **Use show mapping** removes that override. Changing one assignment leaves other targets and their takeover state alone unless their shared controller moved.
- **Range.** Map the two endpoints linearly in dB for this experiment. The preview uses −24 to 0 dB and whole-number endpoints. Reject identical endpoints. If a recalled or manually edited level is outside the assigned interval, hold it and show the problem. The player can widen the interval or move the on-screen fader into range. Never clamp a recalled show level silently.
- **Pickup.** Find the nearest physical position for the target, including reversed ranges. An exact match at recall can follow immediately. Otherwise catch the first movement that reaches or crosses the marker. Leave the level unchanged on that event, even if several controller values were skipped. From the actual contact position, use Scale for the remaining movement to avoid a second jump.
- **Scale.** Anchor the current position and gain. Interpolate separately toward each assigned endpoint. Once a physical end is reached through that interpolation, restore normal full-range travel. If initially resting at an end, use the available direction. Check the feel of short travel and coarse controls with the player's keyboard.
- **Timing.** Restore the scene, resolve its current faders and mappings, then pair each target level with the latest physical position. Preserve endpoint visits and pickup crossings when combining rapid controller messages. Keep [note and pedal releases](midi-engine.md#remember-each-press-until-its-release) independent. Check the one-block ramp with a physical controller at different buffer sizes.
- **Storage.** Save logical mappings, direction, endpoints and behavior in the project. Keep live positions, captured candidates, Scale starting points and pickup state out of saves. Use the existing [per-scene fader preferences](project-storage.md#scene-recall-during-a-show) to decide which level to recall.
- **Other control types.** Use press edges for Next Scene and Panic. Keep sustain separate and deliver pedal-up to earlier sounds even while learning. Relative encoders need an explicit increment format. Motor feedback needs separate testing. The absolute fader rules do not cover those devices.

## What still needs real testing

The walkthrough is silent, uses two sample scenes and resets on reload. It handles absolute controller assignments for Main faders only. It does not open devices or change the separate Rack example.

On Debian and Windows 11, test the same controller numbers on two keyboards, rapid sweeps over a marker, reconnects, reversed ranges, a sustained chord during Learn and changing scenes while a knob is moving. Check the measured Main output for unintended steps, confirm the monitor mix stays independent and verify that Rindra consumes assigned commands without sending them to an instrument a second time.
