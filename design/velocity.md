# Step 15 · Playing by touch

[Open the Studio Strings editor](rindra.html#velocity) · [Keyboard splits](midi-routing.md) · [Held notes](midi-engine.md) · [Product design](conception.md)

The trigger range decides which strikes play a layer. The response curve decides how strongly it plays each accepted strike. The [command-line player](../README.md#shape-velocity-per-layer) implements both. The interactive editor and scene controls below are proposals.

![A strike at 90 on Stage 88 sends 90 to the piano, 37 to the strings and 90 to the pad.](velocity.png)

## Try a piano with strings

In **Piano & Strings**, select **Studio Strings → Edit response**. Drag across the plot or use the gold slider to test a strike. Try the numbered shortcuts beneath it. The dashed line shows an unchanged strike. The colored curve shows what the selected layer would send when its key and channel also match. **One key press** checks the routes on this keyboard.

| C4 on Stage 88 | Piano | Strings · Immediate | Strings · Gradual | Pad |
|---|---|---|---|---|
| 79 | 79 | No attack | No attack | 79 |
| 80 | 80 | 80 | 1 | 80 |
| 90 | 90 | 90 | 37 | 90 |
| 110 | 110 | 110 | 110 | 110 |
| 127 | 127 | 127 | 127 | 127 |

This compares two alternative settings for **one** strings layer. Use **Immediate** for a clear accent. Try **Gradual** when the strings should join more gently. The example starts with Gradual and uses a linear curve. New layers use [Immediate entry by default](implementation-baseline.md#behavior-to-preserve). A low MIDI velocity can change the attack, loudness or sample selected by the instrument. Listen to the actual patch before relying on the effect.

- **Change the blend.** Move **End of ramp** from 110 to 95. The same strike of 90 now sends 64 to the strings. A shorter transition brings them in faster. The piano and pad still receive 90.
- **Try a split.** Select B2. In this Rack scene the strings start at C3, so they receive no attack even at 127. The separate [keyboard study](midi-routing.html) uses different zones and starts its strings at C4.
- **Switch sounds.** To replace one sound with another, use 1–79 on the first layer and 80–127 on the second. Choose Immediate for the second if it needs a full attack at the boundary. Overlapping ranges play both sounds. A gap leaves those velocities silent unless another route matches.
- **Keep a consistent attack.** Select **Fixed** and enter 96. Every matching strike sends 96. The trigger range still applies. This can be useful when a patch should respond consistently.
- **Apply to layer** updates the selected layer only. **Cancel** or Escape discards the draft. **Reset edits** restores the values present when the editor opened. The preview is silent and resets on reload.

## Routing and response

1. Match input, channel and physical key. Test each route independently using the original velocity. Both bounds are inclusive. A zero-velocity Note On is a release. Never turn it into a quiet attack.
2. Use **Immediate** to feed the played velocity directly into the response curve. For **Gradual**, start at 1 on the minimum velocity and interpolate up to the normal curve at the chosen end. With a minimum of 1 both entry modes coincide. A single-velocity range has no transition. Hide the entry control in these cases and for Fixed.
3. For input `v`, minimum `m` and ramp end `e`, the interpolated value below `e` is `r = 1 + (v − m) × (e − 1) / (e − m)`. Otherwise use `r = v`. The editor initially suggests 30 velocity steps above a new minimum, limited to the maximum.
4. Set `u = (r − 1) / 126`. Linear uses `u`, Soft uses `√u` and Hard uses `u²`. Convert the result back with `1 + 126 × result`, round once, then limit to 1–127. Fixed bypasses this calculation. The Rack and the keyboard example use the same mapping function.
5. Send to the matching destination after its transpose rules. Keep the [original note ownership](midi-engine.md#remember-each-press-until-its-release) through range edits, pedal holds and scene changes. A new curve affects the next attack. Never move a mixer fader to imitate a per-note response.

## Implemented in the player

Set the range, curve and optional ramp in any order after the layer's `--vst3` path. Omit the ramp for Immediate. The [startup checks](../src/audio/play/response.rs) reject ramps for Fixed, for a minimum of 1 and for single-velocity ranges. The [core](../crates/rindra-core/src/controls.rs) prepares all 127 attack results before playback. The [rack](project-storage.md#implemented-rack-snapshots) stores the controls and rebuilds the table on open.

[Worker tests](../src/audio/play/tests.rs) check the piano and strings values above, repeated strikes, split boundaries and releases through a transpose change. The [recovery test](../src/audio/play/recovery.rs) checks a new strike at 90 after a worker stalls with sustain held. The replacement receives 37. See the [recorded VST3 checks](live-vst3.md#saved-velocity-response).

## Further checks

For live editing, publish a complete table together with the layer's routes at a block boundary. Keep monitor sends, faders and temporary transpose independent.

- Hold a note at 90, raise the minimum to 100 and press the same key again. The original strings must receive their release. The second strike at 90 should skip them.
- Test single-value ranges at 1 and 127, shared boundaries, two keyboards playing the same pitch and a physical split with transpose active.
- Compare the values on the real keyboard with the plugin's received events. Check whether the player can reach the full range comfortably. Listen for a sudden jump at entry, especially with sampled strings, velocity-switched patches or plugins that use another controller for dynamics.
