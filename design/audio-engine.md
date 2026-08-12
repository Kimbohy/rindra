# Step 10 · Keeping the other instruments playing

[Product design](conception.md) · [Try a plugin failure](audio-engine.html) · [Technology comparison](technology-review.md) · [Rehearsal tests](performance.md)

**Agreed priority.** If separate protection for all the loaded instruments is too demanding, first offer to load fewer layers while keeping every remaining instrument separate. The player chooses which layers to leave out. The scheduling and recovery rules below are proposals to test on Debian and Windows 11.

## What the player would hear

Hold a piano chord with strings and pad layered over it. If the strings freeze, the piano and pad should finish normally in Main and Monitor. Only the musician should hear the console return. Keep the scene selected, show the affected sound and let the player finish the song before attempting recovery.

[Open the silent study](audio-engine.html). Choose **Separate**, **Grouped** or **Inside Rindra**, then try **Prepare recovery**. The example uses three native plugin instances. **Setup overload** lets you try a smaller set without changing the saved arrangement. All faults, levels of protection and recoveries are illustrative.

![Strings have stalled. The piano and pad continue to both mixes. The console return reaches only Monitor.](audio-engine.png)

| Mode for comparison | Where the plugins run | If the strings process stops |
|---|---|---|
| Separate · preferred | Each independently loaded instrument instance has its own process. | Only the strings should stop if the processes have no shared failure. |
| Grouped · comparison | Both Kontakt patches share a process. Pianoteq has its own. | Strings and pad can disappear together. |
| Inside Rindra · comparison | Plugins run directly in the mixer process. | A fatal crash can stop the whole rack. A long call can delay both mixes. |

[Bitwig's hosting modes](https://www.bitwig.com/userguide/latest/vst_plug-in_handling_and_options/) provide a useful example of this tradeoff. Rindra should never switch to shared or direct hosting automatically when overloaded. Whether to expose either alternative to musicians remains open.

**What counts as separate?** A layer is a musical route. Several routes may deliberately play the same piano instance. That piano renders once, has one state and can fail as a unit. Two patches inside one multitimbral Kontakt instance also share its fate. Use two instances to test independent recovery. [yabridge documents shared processing for instances of the same Windows VST3](https://github.com/robbert-vdh/yabridge#plugin-groups). Verify the actual bridge processes for each worker arrangement on Debian. Where independence is unverified, identify all potentially affected sounds in setup.

## When the laptop is overloaded

1. During setup, rehearse the busiest transition with outgoing tails, incoming notes and all mixes active. Show whether the problem is memory while loading, missed deadlines while playing or still unknown.
2. Offer **Load fewer layers** first. Show the instruments each layer uses and every scene it affects. If another route still needs the same instance, removing a single layer may free little memory. Explain this before the player applies the change.
3. Leave the selected sounds unloaded for this session. Preserve their routes, state and levels in the project. Mark them as intentionally unloaded, separately from a missing plugin or library. Show any scene that would be left entirely silent. Use the [Flexible mode decisions](performance.md#flexible-mode--acceptance-cases) for partial scenes.
4. Rerun the same rehearsal. If it still fails, offer a further reduction or a larger buffer with the estimated extra delay. Never unload a sounding instrument or change protection behind the player's back during a song.

## What runs where

| Owner | Responsibility |
|---|---|
| Rindra control thread | Prepare routes, launch and check plugin workers, load presets, manage windows and recover state. Publish a complete routing change at a block boundary. Retire old data away from the audio thread. |
| MIDI router | Timestamp each input and track its keyboard, channel, key, destination instance, transposed pitch and pedal. New notes use the current scene. Releases go to the instances that started the notes. |
| Instrument worker | Own one plugin instance and its editor. Receive timed events, render each block once and publish all output buses together. A disposable scan process handles discovery separately. |
| Rindra audio callback | Own the device clock, collect completed audio without waiting, apply gains and mix the buses. Keep the return on a dedicated Monitor path. No plugin loading, blocking locks, disk access or worker restarts. |
| Display | Read meter and health snapshots. Show affected layers without stealing keyboard focus or stopping the current scene. |

Use bounded, preallocated event queues and shared audio buffers per worker. Keep ordered note and pedal events distinct from continuous fader updates that can be combined. Reserve a way to silence and reset a destination even when its queue is full. Losing a release must never silently leave a note playing. Panic must reach active and retiring sounds and invalidate queued audio. The [PortAudio callback guidance](https://files.portaudio.com/docs/v19-doxydocs/writing_a_callback.html) explains why blocking operations are dangerous here.

## The timing proposal

Test one block of buffering between workers and mixer. At each device callback, the mixer reads the previous completed interval and requests the next interval from all workers in parallel. During startup, prime the first interval with silence. Each worker communicates through its own buffers. The mixer never waits for one worker before reading another. Keep the [candidate host's synchronous calls](technology-review.md#what-the-host-source-changes-about-the-test) inside workers.

| Callback | Piano and pad | Strings | Mixer output |
|---|---|---|---|
| 41 | Block 40 ready | Block 40 ready | Mix all three for 40. |
| 42 | Block 41 ready | Block 41 missing | Mix piano and pad for 41. Suppress the missing path. |
| 43 | Block 42 ready | Only stale block 41 available | Discard the stale strings. Never shift their old notes into block 42. |

Tag every result with the worker generation, starting sample and frame count. Only accept the expected interval from the current generation. A restored worker gets a new generation. Old results cannot reappear after a restart. On scene changes, keep outgoing workers alive until their held notes and tails finish. A ready scene change by itself must not invalidate those releases.

| Fixed block at 48 kHz | Extra delay for one worker stage |
|---|---|
| 64 frames | 1.33 ms |
| 128 frames | 2.67 ms |
| 256 frames | 5.33 ms |

At 128 frames, three parallel instruments still add one 2.67 ms stage. Their combined CPU demand can make the deadline harder to meet. A second separately buffered effect in series could double this added delay. Start with the built-in mixer processing, then measure external effects before choosing their placement.

These figures describe only the proposed buffer. Measure the full path from physical key press to sound separately. [CPAL can deliver variable frame counts](https://docs.rs/cpal/0.18.2/cpal/enum.BufferSize.html). Test a fixed delay in samples with preallocated buffers, splitting and joining intervals across device calls. Recheck the choice if a device delivers callbacks too large to meet that delay. Never assume that the previous callback has exactly the size needed now.

Use the [VST3 processor's latency and tail reports](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IAudioProcessor.html) when aligning layered sounds. Check the result with a simultaneous test impulse. Hold alignment stable through a dropout so the piano never jumps in time when strings disappear. Keep the independent console return out of instrument compensation. Measure input monitoring separately.

## Recovery rules to test

- **Editor stuck, audio healthy.** Leave audio playing. Defer editor repair.
- **One late block.** Silence the missing interval. Test a short fade to limit clicks. Resume at the correct time only if event order and state are intact. Record the dropout even if the player hears no click.
- **Repeated misses, lost note state or worker exit.** Mute the affected paths on all buses. Stop new attacks to that worker. Keep the other workers and the console return running. A supervisor can offer to prepare a replacement off the live path. Test the cutoff for repeated misses before fixing a default.
- **Restored and checked.** Wait for **Enable for new notes**. Reconcile controller state, including sustain, before the next attack. Never replay held notes or deliver a release from the failed generation to a fresh note. If the player changed scenes, only current routes can rejoin.
- **Device, mixer or system failure.** Separate plugin processes cannot protect against every audio interruption. Preserve the selected outputs and require confirmation before changing hardware.

## How we will judge the prototype

Use [experiment F](technology-review.md#first-experiment-when-implementation-starts) with a controlled test plugin. Capture the piano and pad before summing and compare them with an identical fault-free run using deterministic signals. Verify no skipped or repeated samples in healthy paths, no stale audio after recovery and zero return signal in Main. Repeat with the sustain pedal down across a scene change, including a repeated note on a second keyboard.

Run separate native instances on both operating systems, then two bridged instances of the same VST3 on Debian. Record actual process sharing, observed worker misses, device underruns, memory, alignment and measured key-to-sound delay on the [test sheet](test-run.md). Keep a successful recovery test distinct from a clean normal rehearsal. None of these audio results have been measured yet.
