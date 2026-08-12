# Step 14 · Mixer effects for live playing

[Product design](conception.md) · [Try the silent mixer](mixer-effects.html) · [Output routing](audio-routing.md) · [Audio engine](audio-engine.md)

**Agreed scope.** Provide EQ, compression, reverb and limiting without extra downloads. Support external effect plugins later. Keep Main independent of the player's monitor and keep the console return private. Start with the playable instrument rack before adding processing.

**Proposal for review.** Set up one reverb for the audience and leave headphones dry until the musician asks for an effect there. Share Main settings across the show, with optional scene changes to individual reverb sends. This lets a player lift the piano into a bigger chorus without switching plugins or changing the monitor mix. New projects start with all effects bypassed. The example is a prepared song.

## Plugin-style editors

**Agreed.** Give every built-in effect a dedicated graphical editor. The EQ needs a spectrum analyzer and multiple freely adjustable bands. Click an effect's name or **Edit** in the [mixer](mixer-effects.html) to open it. **On / Off** remains available directly in the mixer. Editing a bypassed effect previews the settings while keeping the bypass state.

![Six colored bands over a simulated spectrum with the third band selected at 310 Hz](effect-eq.png)

### Try the parametric EQ

1. Open the [Main EQ](mixer-effects.html#eq). Choose **Piano & strings**. Drag the orange point up to boost 310 Hz, or left and right to change frequency. Scroll over the point to change Q. Higher Q narrows a bell. Adjust the dial or type a value below it for precise control.
2. Choose **Bell**, **Low shelf**, **High shelf**, **Low cut**, **High cut** or **Notch** for any band. Cut and notch controls use frequency and Q. The gain dial becomes unavailable for these shapes. Their handles sit on the center line.
3. Double-click the graph to place a new bell, or press **+ Band**. Select a numbered chip to reach overlapping points. Bypass one band, change its shape or remove it. This study allows 1–12 bands. The final capacity and default band count are open.
4. Toggle **Input** and **Output** separately or **Freeze** the example spectrum. Keep adjusting filters while frozen. The cream line shows total response including output gain. The colored dashed line shows the selected band's contribution. The left axis measures EQ gain in dB. The right axis shows example spectrum levels in dBFS.

The spectrum uses synthetic piano and string peaks. The preview calculates the response at 48 kHz using the [W3C Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/) biquad equations. The output trace adds this response to the sample spectrum. It is an illustration of the proposed settings even when the effect is bypassed.

### Comparing and reusing settings

Each effect on each mix has two independent settings, **A** and **B**. Start in A, use **A → B** to copy the current sound, switch to B and experiment. Switch back to compare. Copy replaces the other slot. An asterisk marks a modified preset. **Save** makes a new named preset available to both mixes for that effect. Applying a preset copies its controls and leaves the receiving mix's bypass state alone.

Drag dials vertically, hold Shift to make finer adjustments or use arrow keys. Double-click a dial to reset it. Press Escape or click × to return to the mixer. Settings stay in memory when the window closes. Reloading clears this silent study, including any named presets. The proposed application should keep an editable copy of the chosen sound in the project even if the user later removes the preset from their library.

### Visual feedback during a performance

For the eventual Rust build, show real input and output spectra for the selected EQ, track level and gain reduction for dynamics, and show the reverb's timing and decay. Use the effect's own signal taps so the Main analyzer never includes the console return. A bypassed processor should show the actual passing signal and distinguish any preview curve from it.

Let the audio thread publish bounded sample copies without waiting. A separate analysis task can compute spectra and discard old display updates if the UI falls behind. Stop unnecessary analysis when the editor closes. Keep audio running while a graph is frozen. Test editor opening, rapid filter sweeps and reduced display rates during the busiest 15-instrument transition. Measure CPU, display latency and audio deadlines with the window both open and closed.

## Try the chorus

![Side-by-side effects for the audience and the player, showing the verse with reverb on Main and dry headphones](mixer-effects.png)

A **send** controls how much of an instrument goes into the reverb. The fader still sets its level in the mix. Use a send to make the piano sound more distant while leaving its direct level alone. Move the send all the way left to stop feeding the reverb.

| In the [interactive example](mixer-effects.html) | Expected result |
|---|---|
| Switch from Verse to Chorus. | The Main piano send rises from −21 to −9 dB. Strings rise from −15 to −12 dB. The headphone reverb stays off. |
| In Chorus, move the piano send. Return to Verse. | Chorus keeps its own settings. Verse follows the shared settings. |
| Choose **Shared across scenes** in Chorus. Change a send and return to Verse. | Both scenes now follow the same edit. **This scene only** starts with a copy on first use. Switching back to it restores any earlier local edits in the example. |
| Turn on headphone reverb. Change its decay, bypass it and turn it on again. | The settings survive bypass. They stay the same in both scenes. Main is untouched. |
| Enable the Main limiter with 2 ms of lookahead. | Main shows 96 frames of added delay at 48 kHz. Headphones still show zero added frames. |

The preview illustrates controls and delay arithmetic. It runs in memory and resets on reload. Each linked study has its own sample data. There is no audio, plugin processing, project saving or hardware routing in this example.

## What reaches each output

1. Render an instrument once. Split its output into independent Main and monitor paths **before** the Main fader. For microphone and guitar channels, keep the input off until assigned.
2. In each mix, apply that instrument's level, pan and mute. Send a copy of this signal to that mix's reverb. Sum the direct sound with only the reverberated sound. A Main mute stops new Main reverb input from that instrument. Its old reflections can finish.
3. On the instrument sum for each mix, apply EQ then compression. Keep the console return out of the reverb, EQ and compressor so the band cannot drive the compression on the player's piano. Add the private return to the selected monitor after this stage.
4. Apply the mix master, then its optional limiter, then the assigned output. The monitor limiter acts on the combined monitor signal, including the return. The Main limiter has no connection to that signal. A missing monitor output stays silent until restored.

Keep a separate reverb history for each mix that uses one. A player with 15 instruments can feed one room on Main. Turning on a room in headphones uses a second processor. A monitor with reverb off needs no continuously running room once its tail ends. Budget for active and retiring rooms in custom mixes too.

**Routing checks.** Reject cycles and any route from private audio to an audience bus, including sends, groups, sidechains and plugin outputs. Recheck on project load, graph edits, device changes and recovery. Keep private histories out of public processors even after a bus is reassigned. Build and clear new state before exposing a public path. Never fold monitor audio into Main on a single stereo output.

### Adding a track effect later

An **insert** processes a signal as it passes through the track. Select the instrument in the mixer and choose **Add effect**. Default to the mix currently on screen. Show the affected outputs by name before applying the change. For example, a piano EQ can have three useful placements.

| Apply to | Position | Who hears the change |
|---|---|---|
| Concert Grand · Main | After the split, before the piano's Main level and reverb send | The audience hears the brighter piano. Headphones stay unchanged. |
| Concert Grand · Headphones | After the split, before the piano's headphone level and reverb send | Only the player hears the brighter piano. |
| Concert Grand · All mixes | Once on the instrument, before the split | All current and future mixes that receive the piano hear the change. List any additional buses and monitor mixes before confirming. |

Use the same placement rules for built-in and external inserts on instruments, microphones and guitars. A group insert affects all tracks routed through that group. A shared insert also shares its delay and failure across its destinations. Keep the dedicated console return outside those source and group chains. The preview covers mix processing and sends only.

## Controls and scene changes

| Open editor | Editable parameters | Visual feedback in the study |
|---|---|---|
| [Reverb](mixer-effects.html#reverb) | Decay, pre-delay, room size, damping, diffusion and return level | [Early reflections, room tail and high-frequency decay](effect-reverb.png). The mixer keeps the individual sends. |
| [EQ](mixer-effects.html#eq) | Band count, filter shape, frequency, gain, Q, band bypass and output trim | Input and output spectra, individual response and combined curve. |
| [Compressor](mixer-effects.html#compressor) | Threshold, ratio, attack, release, knee and makeup gain | [Transfer curve and two seconds of level and gain reduction history](effect-compressor.png). Compact screens prioritize history. |
| [Limiter](mixer-effects.html#limiter) | Input gain, ceiling, release and lookahead | [Example peaks before and after limiting](effect-limiter.png), ceiling, maximum reduction and added frames. |

These displays illustrate changes to the settings. The selected Rust processor must expose the needed controls or be adapted or replaced. Verify the output with test signals before relying on any indicated reduction, ceiling or delay.

**Scene edits.** The first proposal stores show settings by mix, plus optional per-scene Main send values. The scope selector applies to both sends in that scene. Keep monitor controls, output processing and physical assignments stable. These send edits are separate from [Main fader recall and temporary transpose](project-storage.md#scene-recall-during-a-show). **Save project** stores intentional mix edits. **Revert Scene** restores the scene's send choices and leaves shared settings alone. Never save ringing audio or detector history.

**Continuity.** Ramp controls on the current audio timeline. A shared instrument has one audio stream, so a changed send also affects its still-ringing input. The existing reverb tail continues. Prepare a second instance for completely independent overlapping sounds. Panic must silence queued sound and discard old effect tails before enabling fresh input. Keep the monitor-only return independent of instrument resets.

**Changing the sound.** Start with a fixed room and effect order during Live mode. Prepare changes to room algorithms, insert chains and delay lengths during setup. For a future live change, prepare and warm a replacement separately, align direct paths and crossfade only when there is enough processing capacity. Otherwise keep the current setup and explain which change is pending. The silent study lets you compare setup values instantly.

## Rust components to try

Keep Rindra's mixer responsible for routing, send levels, smoothing, bypass, meters, timing and recovery. Give each processor a small adapter for preparation, bounded block processing, latency, tail status and reset. Save versioned Rindra parameters in physical units. This lets us replace a library without rewriting a setlist. Recheck sound and state compatibility on each upgrade.

| Candidate and declared license | Why test it | What could rule it out |
|---|---|---|
| [biquad 0.6.0](https://docs.rs/biquad/0.6.0/biquad/) · MIT or Apache-2.0 | Start with its Direct Form I filters and [shelf and peaking coefficients](https://docs.rs/biquad/0.6.0/biquad/coefficients/). Keep separate left and right histories. | Sweep the controls during sustained chords. Check clicks, extreme frequencies and invalid settings at every rate. Match bypass gain. |
| [FunDSP 0.23.0](https://docs.rs/crate/fundsp/0.23.0) · MIT or Apache-2.0 | Try its [stereo reverb](https://github.com/SamiPerttu/fundsp/blob/8479a70d813d539c67a908f88e65f6b0b344122e/src/prelude.rs#L1717-L1762) on the parallel send and [lookahead limiter](https://github.com/SamiPerttu/fundsp/blob/8479a70d813d539c67a908f88e65f6b0b344122e/src/dynamics.rs#L151-L237) on one output. Evaluate a build without optional file and FFT features. | Measure the 32 delay lines with several simultaneous rooms. Check limiter startup, overshoot, allocation and changing sample rates. |
| [OxiMedia Audio 0.2.1](https://docs.rs/crate/oximedia-audio/0.2.1) · Apache-2.0 | Compare its [stereo-linked compressor](https://github.com/cool-japan/oximedia/blob/a4086367931853a8191f6f7227ebc1e392328947/crates/oximedia-audio/src/dsp/compressor.rs#L356-L382) at zero lookahead. One peak detector drives both channels. | Its interleaved path takes 64-bit samples. Include conversion cost and dependencies in the comparison. [Changing configuration](https://github.com/cool-japan/oximedia/blob/a4086367931853a8191f6f7227ebc1e392328947/crates/oximedia-audio/src/dsp/compressor.rs#L289-L301) replaces the detector without rebuilding the delay buffers. Check parameter changes for jumps and prepare delay changes separately. |

**Block sizes.** FunDSP's [block limit](https://github.com/SamiPerttu/fundsp/blob/8479a70d813d539c67a908f88e65f6b0b344122e/src/lib.rs#L44-L48) is 64 frames. Process a 128-frame callback as two consecutive slices inside that same callback. For 137 frames use 64, 64 and 9. Preserve filter history and sample offsets. This split alone requires no extra device buffer.

**A setup risk found during review.** The [limiter clears its buffer on a rate change](https://github.com/SamiPerttu/fundsp/blob/8479a70d813d539c67a908f88e65f6b0b344122e/src/dynamics.rs#L186-L205). Its [allocation step](https://github.com/SamiPerttu/fundsp/blob/8479a70d813d539c67a908f88e65f6b0b344122e/src/dynamics.rs#L232-L237) requests the difference between target and capacity. Rust's [Vec::reserve](https://doc.rust-lang.org/std/vec/struct.Vec.html#method.reserve) counts additional elements from the current length. An empty buffer with room for 44 frames can therefore remain at 44 when the target rises to 48.

On Debian with Rust 1.100.1 a small isolated check reserved 44 stereo frames, filled and cleared the vector, requested four additional frames and filled 48. Capacity stayed at 44 after the request and grew to 88 during filling. This checks the reservation pattern only. No FunDSP audio ran. Prepare a fresh processor at the negotiated rate, reserve and prime it off the audio thread, then verify no allocation during the first real block, reset or restart. Reject any path that still allocates during playback.

## How much delay does the player feel?

Lookahead holds back the signal so a limiter can respond to an upcoming peak. At 48 kHz, 1, 2 and 5 ms mean 48, 96 and 240 frames. The preview counts this delay on the direct path. It assumes no buffering for EQ or compression and keeps the direct signal out of the reverb delay lines. A displayed zero means no extra buffering from these effects in the model. Actual key-to-sound time includes the keyboard, host, plugin, worker and device.

Keep third-party effects in isolated workers for evaluation. A separate serial effect with one [128-frame worker interval](audio-engine.md#the-timing-proposal) adds about 2.67 ms at 48 kHz before the plugin's own reported delay. Count each serial stage once. Keep unrelated monitor paths independent. Compare direct attacks on a common output with an impulse. Preserve the intended time of reverb reflections.

If a parallel effect stalls, stop its wet contribution and keep the direct sound. Never replay late audio. For an insert, offer a prepared, delay-matched bypass only when the player has allowed dry fallback. A broken output limiter or other essential processor should flag and mute the affected route until the player confirms how to proceed. Test failures with controlled signals. Never advertise a limiter as a guarantee against overload.

## Rehearsal checks

Use the [same test record](test-run.md) on Debian and Windows 11. Begin with all processing bypassed, then add one effect at a time. All audio results remain pending.

- **Mix independence.** Capture Main and Monitor with distinct deterministic source signals. Change the Main sends and confirm the monitor recording stays identical. Inject only the console return. Main must stay silent through tails, effect bypass, bus edits, output loss and restoration.
- **Playing feel.** Compare impulse positions with each effect on and off. Use asymmetric stereo transients, silence at startup, repeated loud attacks and sustained chords. Record delay, peak overshoot, stereo balance, clicks and recovery after silence. Measure physical key-to-sound delay separately.
- **Scene changes.** Change Verse to Chorus under sustain. Check continuous reflections, correct releases, smooth send changes, independent monitor levels, bypass and Panic. Save a send edit with live transpose at +2. Reopen with the saved send and the configured starting transpose.
- **Load.** Try 5, 10 and 15 instruments, multiple monitor rooms, an external input and the largest expected transition. Log worst callback duration, allocations, missed deadlines, memory and CPU. Repeat at 44.1 and 48 kHz, with variable block sizes and after a sample-rate change. Never change buffer sizes or unload layers on stage without the player's choice.
