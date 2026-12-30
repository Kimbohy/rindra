# Rindra · Product design

[Starting decisions](implementation-baseline.md) · [First build plan](first-playable.md) · [First setup](first-sound.html) · [Interactive desktop mockup](rindra.html) · [Scene change walkthrough](scene-change.html) · [Wordmark and icon](logo/preview.png)

The previews use sample data. They illustrate the musician's workflow. No audio, MIDI, plugin loading, persistence or performance measurement takes place.

**For current implementation status, see the [development handoff](../HANDOFF.md).** These design notes preserve the original planning sequence. Statements about pending tests and the initial scaffold reflect the time of writing. Steps 19–21 record the starting choices where earlier proposals left options open.

## Agreed direction

Rindra is a free, open-source Rust instrument rack for practice, studio work and live performance. Prioritize stability, low latency, modest resource use and a fluid interface. Debian is the reference platform. Support other Linux distributions where practical and develop for Windows 11 x64 alongside Debian. Windows 10 remains unverified. A future macOS application is a possibility. Hosting macOS plugins on Linux is outside the current scope.

Keep the audio engine, plugin hosting, device access and interface replaceable independently. Evaluate existing components before writing our own. Aim for broad plugin compatibility and verify each platform, format and instrument separately.

- Play a single instrument or layer several from multiple MIDI keyboards. Start with a typical project of 5–15 instruments. This is a design target rather than a product limit.
- Configure individual levels, splits, velocity ranges and response. Change scenes without cutting off held notes.
- Support spontaneous Free Play and prepared setlists, with control from MIDI devices, pedals, computer keys and the screen.
- Provide independent audience and monitor mixes, multiple audio outputs and a return from the external console.
- Support [optional AI-assisted setup](ai-control.md) through a shared control API and a local MCP adapter. Start with read-only diagnostics. Keep playback independent of the assistant and require approval for setup changes.
- Use a hybrid interface with clear instrument rows, mixer faders and a fixed Live layout. Make common actions easy to find and keep advanced routing accessible. Custom player layouts can wait.
- Prioritize the Windows build of Pianoteq, Kontakt libraries and a B3 organ. Only the Windows build of Pianoteq is available for this setup. The organ could be Waterfall B3 or Hammond B-3X. Keep both possibilities open until identified. Windows plugin activation, editing, restoration and performance on Debian need testing.
- Plan for built-in and external effects after the basic rack works. Leave recording, backing tracks, metronome and custom performance layouts for later.

### Approved wordmark and app icon

Keep **rindra** lowercase, in one piece and on one line, including inside the [app icon](logo/rindra-icon.svg). In the [approved wordmark](logo/rindra.svg), the letters **rin** form an upside-down piano keyboard. The black keys rise from the bottom edge. Leave the white keys flat, without lighting, shadows or a triangular detail on the left of the **n**. Keep the narrow gap in the **n** close to the spacing between the tops of **r** and **i**. The [preview](logo/preview.png) shows the result. Earlier experiments with note names and an unsplit **n** were superseded.

### Where to find the details

This is a decision record. The numbered sections below retain their original numbers. Use the written behavior over an isolated option letter. Examples in the interactive studies illustrate the workflow and do not establish defaults.

| Topic | Detailed notes |
|---|---|
| Playing, layering and changing sounds | [Scene and setlist decisions](#step-04--instrument-pool-scenes-and-setlists--agreed), [MIDI routing](midi-routing.md), [note ownership and sustain](midi-engine.md), [velocity](velocity.md) |
| Controller and scene recall | [Physical fader Pickup and mapping](midi-learn.md), [per-scene fader and transpose settings](project-storage.md#scene-recall-during-a-show) |
| Audience, monitors and returns | [Audio routing](audio-routing.md), [processing and effect editors](mixer-effects.md) |
| Interface and setup | [Rack, Mixer and Live study](rindra.html), [first sound](first-sound.md), [GUI comparison](gui-comparison.md) |
| AI assistance and automation | [Permissions, practical examples and implementation order](ai-control.md) |
| Instruments, operating systems and stability | [Plugin compatibility](plugin-hosting.md), [Windows and local network testing](platforms.md), [worker isolation](audio-engine.md), [rehearsal plan](performance.md) |
| Architecture and implementation | [Rust architecture](rust-architecture.md), [technology comparison](technology-review.md), [starting decisions](implementation-baseline.md), [current handoff](../HANDOFF.md) |

## Step 04 · Instrument pool, scenes and setlists · Agreed

### What happens when you change scenes?

**The new scene decides where the next key press goes. The original instruments still receive the releases for notes they started.**

![Playing G again after a scene change](scene-change.png)

In the [five-step walkthrough](scene-change.html), select **Play again** and toggle **Try with organ unavailable** to compare outcomes. The example uses the **Piano & Bass** and **Organ & Bass** scenes in the [Rack](rindra.html).

| What you do | What you should hear |
|---|---|
| Play a piano chord on Stage 88 and hold a bass note on Upper 61 | Both instruments sound. |
| Press the Stage 88 sustain pedal and release the piano keys | The chord rings. The other keyboard remains independent. |
| Select Organ & Bass | The bass continues without a second attack. The organ waits for a fresh note. |
| Play G again on Stage 88 | The organ sounds over the sustained piano G. The organ ignores sustain in this example. |
| Lift the pedal with G still held | The piano decays. The organ and bass continue until you release their respective keys. |

**Flexible mode (B).** If the organ is unavailable, enter Organ & Bass and advance the setlist with bass playing. Warn that the organ was skipped. The previous piano chord still receives its pedal release, but new notes on the lower keyboard have no active destination. Keep the missing layer in the saved scene.

![Flexible mode with only the bass available](scene-change-flexible.png)

### What belongs to a scene?

| Scope | Contents | During a switch |
|---|---|---|
| Project rack | Loaded instruments and their plugin presets | Keep prepared sounds available. Share an instance when its internal sound can stay the same. |
| Scene | Enabled layers, keyboard routes, channels, key and velocity ranges, curves, transpose, pedal response, main levels, pan and mutes | Apply new routing together. Let departing sounds finish. Smooth gain changes on shared channels. |
| Monitoring | Independent per-instrument sends, headphone master and console return | Keep the musician's balance across scene changes. Active instruments still follow the scene. |
| Output setup | Physical output assignments and main master | Keep stable even when changing songs. Default the console return to headphones only. |
| Controller assignments | Project defaults with optional scene overrides | Restore the project mapping when an override ends. |
| Setlist | Ordered songs and references to scenes | Reuse sounds without duplicating the rack. Free Play can select scenes directly. |

A shared plugin instance has a shared audio output. Changing its level can affect notes still sounding. For two different presets or independent overlapping levels, prepare separate instances when resources allow. If the second instance cannot be prepared, show that limitation before the performance.

### Checks for a future audio prototype

- Release notes using the original device, MIDI channel, key and all destinations after transposition. Test two keyboards playing the same pitch, overlapping layers, and a split change while holding a chord.
- Deliver pedal release to all instruments sustained by that pedal, even after several scene changes. Check repeated notes, rapid changes and unplugging one keyboard while the other plays.
- Distinguish disabling a layer for new notes from muting its audio. Keep Panic available for recovery, including instruments still ringing from earlier scenes.
- With both stereo mixes available, raise the return and confirm no return signal reaches Main. Changing the headphone mix should leave the audience mix untouched.
- Measure actual latency, memory, missed audio deadlines and audible interruptions on the reference laptop with native and bridged instruments. Include a sustained change between two different Kontakt sounds.

### Presets and saving

- **Agreed scene recall.** Each scene decides independently whether to remember Main faders (on by default) and live transpose (off by default) when revisited during a show. A live pitch change never overwrites the configured starting transpose. Change that value in **Scene settings** to save it.
- [Try Scene settings in Live](rindra.html#live) · [Compare returning to a scene with reopening the project](project-recovery.html#edit)
- Preload the sounds needed for the performance. Allow multiple instances of one plugin. A scene can select a different prepared preset in the middle of a song. Keep the outgoing instance alive through its releases and decay. A preset that is still loading is skipped for that switch. Other prepared layers can play.
- Keep a recoverable working copy of edits. **Save** updates the permanent configuration. **Revert Scene** restores the last saved scene without resetting monitor levels or modifying the plugin state shared by other scenes.
- [Try the saving and recovery examples](project-recovery.html) and [review the storage proposal](project-storage.md).
- The musical goal is agreed. The ability to deliver it for specific plugins, activation systems and available memory still needs verification.

## Step 05 · MIDI control decisions · Agreed

[Try the silent keyboard study](midi-routing.html) · [Routing rules and examples](midi-routing.md)

- Sustain sharing is optional. The musician chooses which instruments follow the same pedal, including across keyboards.
- When the pedal is already down at a scene change, each new layer follows it immediately by default. The musician can choose **Next press** for any layer that should wait until the pedal is lifted and pressed again.
- Physical MIDI controllers can operate Rindra. One control can move multiple parameters, including in opposite directions.
- Instruments follow global transpose by default. Each instrument can opt out or use its own setting.

[Try the controller settings](midi-routing.html#controllers) or [assign a fader with MIDI Learn](midi-learn.html#learn). The study treats a custom transpose as an independent shift. [Compare velocity transitions](rindra.html#velocity) in the Rack. New layers start with a linear response and Immediate entry.

## Step 06 · Audio and monitoring · Agreed requirements

[Try the silent routing study](audio-routing.html) · [Audio routing design](audio-routing.md)

- **Today** Rindra should work with built-in audio alone. An external interface is optional.
- **Later** support independent mixes, including the option to use an external interface and the laptop output together where supported. Preserve flexible output assignment.
- **External inputs** Plan for microphone and guitar channels with optional processing, alongside the dedicated monitor-only console return.

- **Custom mixes** Start with Main and Monitor. Allow any number of user-created buses and monitor mixes within processing and memory limits. Available physical channels limit independent simultaneous feeds.
- **Effects** Include built-in EQ, compressor, limiter and reverb alongside external effect plugins. The mixer should be useful without additional downloads.
- **Setup** Start automatically. Let advanced users select the driver, device, sample rate, buffer and individual channels where supported.

[Try Advanced setup](audio-routing.html#advanced). The preview keeps Main visible beside a selected mix. Hardware profiles that keep physical assignments separate from scenes are proposed. Combined-device timing and recovery need real hardware validation.

## Step 07 · Plugin hosting · Research and proposal

[Try the plugin manager study](plugin-manager.html) · [Debian compatibility findings and component comparison](plugin-hosting.md)

Start with native VST3 on Debian and Windows 11. Test Windows VST3 through a separately installed bridge on Debian as an additional path. Treat installation, licensing, editor interaction, state recall and uninterrupted playing as separate tests. No plugin has been validated in Rindra yet.

## Step 08 · Performance and stability · Draft

[Live behavior, rehearsal sequence and measurement plan](performance.md)

**Agreed.** Flexible mode activates every ready layer and warns about the others. No per-layer requirement flags are needed. A failure in an already sounding plugin is a separate problem.

**Starting behavior.** If no layer of a nonempty scene is playable, keep the previous scene and setlist position. If a skipped sound recovers, wait for an explicit action before bringing it in.

## Windows development · Proposal for review

[One Rust project for Debian and Windows](platforms.md)

Keep Debian as the reference system. Target Windows 11 x64 from the first implementation milestone. Use the dedicated Windows 11 computer for routine testing and the dual-boot laptop for comparisons on the same hardware. Leave Windows 10 compatibility open but unverified. Packaging and release readiness can follow separate schedules.

The [optional local network workflow](platforms.md#optional-local-network-testing) lets the dedicated PC test a selected build when available. Keep normal development and live playback independent of the other machine.

## Step 09 · Technology review · First comparison

[Audio engine and VST3 host comparison](technology-review.md) · [Blank test record](test-run.md)

Start by testing one shared mixer with CPAL on PipeWire and WASAPI, and a replaceable VST3 host. Compare Firewheel for mixer routing. Check whether a stalled plugin can interrupt another instrument, whether sustain releases reach the right sound and where audio goes when an interface is missing. The first review covers released source code and idle Debian settings. The playback tests are pending.

The [implementation decisions](implementation-baseline.md) select the first adapters and the [release plan](build-and-release.md#license-and-packaging) records the Apache-2.0 license. Keep the alternatives in this comparison for failed experiments.

## Step 10 · Live audio and plugin failures

[Try the silent protection study](audio-engine.html) · [Worker design and recovery rules](audio-engine.md)

**Agreed priority.** When the laptop cannot handle every instrument separately, first suggest loading fewer layers. Keep every remaining instrument separate. Preserve the complete saved arrangement.

**Proposed design.** Give each independent instrument instance a worker process. Mix completed audio without waiting for a late worker. Test one extra block of delay and verify which Windows plugins share a bridge on Debian. Keep failed sounds muted through recovery until the musician enables them for new notes.

Choose **Setup overload** in the study to leave a layer unloaded for a rehearsal. The study models outcomes only. Real plugin protection, latency and capacity remain unverified.

## Step 11 · MIDI notes and sustain

[Try the two keyboards](midi-engine.html) · [Routing, timing and release rules](midi-engine.md)

**Agreed.** Give each layer a **Pedal on entry** choice. The default is **Immediate**. With **Next press**, a new layer waits for the player to lift and press the pedal again. The old piano always receives its original pedal release.

**Proposed design.** Track each press by input, channel and original key. Keep its actual destinations through scene changes, transpose, disconnection and worker recovery. Test independent input queues on Debian and Windows 11, including controller bursts, repeated notes and Panic. The study simulates the musical behavior with two independent piano instances.

## Step 12 · Graphical framework · Proposal for review

[Compare Iced, egui and Slint](gui-comparison.md) · [Try the compact mixer](gui-mixer.html)

Prototype Iced first and compare egui on the same mixer. Slint is also a candidate if the two-finger input test and distribution terms suit the project. Native speed, memory and physical touch are unmeasured.

The bundled isolation helper in `vst3-host` 0.12.0 rejects editor commands on Linux and Windows. Test Rindra's own worker with a standalone native editor window for the same instrument instance. Keep the worker independent of the main GUI framework.

## Step 13 · Projects, backups and recovery · Proposal for review

[Try the silent walkthrough](project-recovery.html) · [Storage design and failure tests](project-storage.md)

Save the performance in one portable `.rindra` file. Keep drafts, backup history and physical device assignments local. Follow the [per-scene recall rules](project-storage.md#scene-recall-during-a-show) when returning to a scene. A recalled draft opens separately with outputs muted and identifies any plugin changes that could not be recovered.

Keep missing layers and their original plugin state when saving on another computer. Confirm the new hardware profile before enabling outputs. A small SQLite experiment on Debian checked interrupted transactions and a backup copy. Real plugin recall, Windows transfer and save performance remain unverified.

## Step 14 · Mixer effects · Proposal for review

[Open the parametric EQ](mixer-effects.html#eq) · [Compare Verse and Chorus](mixer-effects.html) · [Effect editors and signal path](mixer-effects.md)

**Agreed interface.** Every built-in effect opens its own plugin-style editor with adjustable parameters and visual feedback. The EQ needs a spectrum analyzer and multiple independently adjustable bands. Keep bypass and a compact summary in the mixer.

**Proposed controls.** Drag EQ bands over the spectrum, adjust dials or enter exact values. Compare two settings with A/B and save named presets. Try [Reverb](mixer-effects.html#reverb), [Compressor](mixer-effects.html#compressor) and [Limiter](mixer-effects.html#limiter). The previews use simulated signals.

Give the player independent Main and headphone processing. Try sharing one room within each mix, with a reverb send per instrument. In the example, Chorus raises the audience's piano reverb while headphones stay dry. The console return stays on its own monitor path.

Start with shared settings and optional per-scene Main sends for review. Show the extra delay before enabling a limiter. Compare reusable Rust components after the basic rack works. The study is silent and device latency, sound quality and CPU costs are unmeasured.

## Step 15 · Velocity layers · Proposal for review

[Edit Studio Strings in the Rack](rindra.html#velocity) · [Playing examples and response rules](velocity.md)

Let the player select a velocity range, entry behavior and response curve for each layer in a scene. Test one physical key at different strengths and see the velocity sent to every active layer on that keyboard. Keep the other instruments' response and the mixer levels independent.

The example uses **Gradual** entry for strings. At a played velocity of 90, piano and pad receive 90 while the strings receive 37. **Immediate** sends 90 to all three with the linear curve. New layers start with Immediate entry. Check the actual sounds and keyboard range in rehearsal.

## Step 16 · MIDI Learn and physical faders

[Try Pickup, Scale and Jump](midi-learn.html#pickup) · [Assign one fader to two sounds](midi-learn.html#learn) · [Controller rules and tests](midi-learn.md)

**Agreed.** Use Pickup for absolute faders. If the physical fader is above the recalled position, keep the recalled level until the player lowers the fader to its marker. Further movement lowers the level. Each linked target has its own marker.

**Starting behavior.** Apply the same rule when approaching from below. Keep Scale and Jump for a later milestone. Let the musician review the input, direction, range and existing assignments before linking a new target or replacing a mapping.

The silent study compares three behaviors, including scene overrides and two keyboards sending the same controller number. Real controller feel, reconnects and audio continuity still need testing.

## Step 17 · From first launch to first sound · Proposal for review

[Try the silent walkthrough](first-sound.html) · [Setup design and tests](first-sound.md) · [See a sustained chord](first-sound.png)

Start with a laptop, one MIDI keyboard and one instrument. In the preview, select **Practice Piano** to try the short path, or **Pianoteq** to compare the Debian and Windows 11 examples. **Advanced** is available throughout.

1. **Check the output.** Show the selected Main destination and offer a quiet test tone on request. Keep a missing saved output silent. [Audio routing](audio-routing.md)
2. **Check the keyboard.** Ask the player to press a key and the sustain pedal. Show the detected input, note, velocity and pedal state. Let the player choose between connected keyboards. [MIDI routing](midi-routing.md)
3. **Load one instrument.** Show whether the sound is ready, needs a library or needs Windows plugin setup on Debian. Show incoming MIDI, instrument output and Main level separately so the player can see where a silent signal stops. [Plugin manager](plugin-hosting.md)
4. **Play, save and reopen.** Try **Hold chord → Press pedal → Release chord**. Lift the pedal, save the rack, change its preset and reopen the saved example. Verify the sound and local device choices. Try **+ Warm Pad** to layer another sound. [Project recall](project-storage.md)

These examples run in memory. Reloading or choosing **Start over** clears the sample save. Setup status, devices, levels and sounds are simulated.

## Step 18 · The first playable build · Scope

[Build plan and first session](first-playable.md) · [Follow one note](signal-path.html) · [Rust architecture](rust-architecture.md)

**First playable build.** Use one MIDI keyboard, sustain pedal, one native VST3 in its own process and one stereo Main pair. On Debian and Windows 11, play, transpose, open the editor, make an audible change, save, quit and reopen. Run the same test on each machine. As soon as the native path works, check the actual Windows Pianoteq format and test the available Windows instruments separately.

**First layered rack.** Add independent levels, splits and velocity response. In [Two layers](signal-path.html#layers), C4 at velocity 90 reaches piano at 90 and strings at 37. Choose **Press pedal → Release C4 → Stop strings**. The piano should keep ringing. [Recover the strings](signal-path.html#failure) and verify that they wait for a fresh attack.

**Rehearsal.** Follow with multiple keyboards, scenes and physical controls, then monitoring, custom buses, setlists, recovery and effects. Test 5, 10 and 15 instruments under load. Keep the [measurement record](test-run.md) separate from these silent examples. Real playback, latency, isolation and plugin compatibility remain unverified.

## Step 19 · Technology and license

[Implementation decisions](implementation-baseline.md) · [Resolved dependency inventory](dependency-review.csv) · [License](../LICENSE)

Start with Rust 2024, a dependency-free musical core and a single workspace. Add CPAL, midir, Iced, SQLite and a dedicated VST3 worker as their milestones arrive. Use Apache-2.0 for Rindra’s original work. Real performance and plugin compatibility require independent tests.

## Step 20 · Development and release

[Machine readiness, build checks and distribution](build-and-release.md)

The Debian laptop has the Rust tools for the first milestone. The proposed dependencies resolved for both target platforms in a temporary directory. Native audio and display builds need additional development packages. The Windows 11 PC can remain offline during local work. Keep test results for each system separate.

## Step 21 · First implementation boundary

[First engine tests](engine-tests.md) · [Expected event trace](note-trace.csv)

Begin with two simulated keyboards playing C4. Transpose one while its pedal is down. Check eight outgoing events, including releases to the original pitches, across several block sizes. Keep the first change independent of a device, plugin or UI. The [offline example](../crates/rindra-core/examples/first_session.rs) runs with `cargo run --example first_session`. The desktop application remains a scaffold.
