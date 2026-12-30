# Step 18 · The first playable Rindra

[Product design](conception.md) · [Follow one note](signal-path.html) · [Proposed Rust architecture](rust-architecture.md) · [Test record](test-run.md)

**Starting scope.** The first playable build should let you sit down at a MIDI keyboard, play one real instrument through the laptop, edit the sound, save it and come back tomorrow to the same sound. The next build should let you add strings under that piano and keep playing if the strings stop responding. Both builds target Debian and Windows 11 x64. All playback tests are pending.

## What belongs in the first build

Start with a single [setup panel](first-sound.html) and one instrument row in the Rack. After the first successful setup, reopen the rack directly when its devices and sound are available. Make Setup and Panic easy to reach at all times. The full mockups also show features planned for later builds.

| The musician can… | The first build needs… |
|---|---|
| Pick the output and check left and right | One stereo Main pair, automatic setup, optional quiet test, device and buffer selection, mute and output level. Preserve a missing pair silently until explicitly restored or reassigned. |
| Play a keyboard with a sustain pedal | One selected MIDI input, note velocity, pedal, global transpose for new notes and Panic. Show MIDI input, instrument signal and Main separately. |
| Load and edit one sound | Check a chosen native VST3 in a disposable process. Run one instance in its own worker. Open, close and reopen its editor while playing. Provide gain, mute and a way to retry an unavailable instrument. |
| Reopen yesterday’s rack | Save one named `.rindra` project with instrument identity, captured state, level, logical routing and starting transpose. Keep device assignments local. Show a failed capture and preserve the last good save. Reopen with keys and sustain released. |

**Why start here?** A missing note is easier to trace with one instrument. Once we can reproduce the same performance after a restart, we have a recording to compare against when we add a second worker.

## First session to repeat on both computers

Use one revision, the same test sequence and the corresponding native versions of a freely available test VST3. Choose a sustaining patch with an obvious editable control. Keep the computer’s actual settings in the [test record](test-run.md).

1. Choose the built-in output. Run the optional stereo check at a low level. Verify the selected keyboard and play a chord. Confirm a softer and a harder strike register different velocities.
2. Start at transpose 0. Hold C4, press the pedal, set live transpose to +2, then release C4. Play the same physical key again. The new note is D4. Lift the pedal with D4 held. Only the old C4 should begin its release. Release D4, then test Panic with the pedal down.
3. Open the plugin editor while playing. Make an audible edit, close it and reopen it. Set the instrument to −9 dB. Save, quit the entire application and reopen the project. Check the edited sound, level and starting transpose of 0. There should be silence until a fresh attack.
4. In a separate run, simulate a missing output and a failed instrument load. Check that the saved destination and sound survive. Verify that recovery requires an explicit action and never replays held notes.

Repeat normal playback three times after warm-up. Record any missed audio deadline, gap, lost or stuck note, unexpected attack or routing change as a failure. Record deliberate faults separately. Aim for under 10 ms from physical key action to audio onset on suitable hardware. Report latency as **unmeasured** when only internal timing is available. A successful first session still needs the [longer rehearsal](performance.md#rehearsal-sequence) before stage use.

## The first layered rack

[Try the two-layer example](signal-path.html#layers) · [Try losing the strings](signal-path.html#failure)

Give piano and strings separate workers, level controls and velocity ranges. Start with piano at −9 dB and strings at −18 dB. In this example the strings use the [Gradual response](velocity.md) from 80 to 110. These patch settings are examples.

| Play C4 at… | Piano receives | Strings receive |
|---|---|---|
| 79 | 79 | No attack |
| 80 | 80 | 1 |
| 90 | 90 | 37 |
| 110 | 110 | 110 |

At 90, sustain both sounds and release the key. Stop the strings worker. The piano must continue without a gap, retrigger or timing shift. Prepare a replacement, enable it and check that only the next strike can start the new strings. Compare the healthy piano output against a fault-free recording from a deterministic test instrument. Save and reopen both sounds, including their independent edits.

## Development order

For current implementation priorities follow the [handoff](../HANDOFF.md#player-progress-and-next-step). The [AI-assisted setup plan](ai-control.md#development-order) adds shared inspection and a read-only MCP adapter before further editor work. Test the manual session above and the assisted path independently. The manual session must work with assistance disabled.

Use the [technology decisions](implementation-baseline.md), [build checks](build-and-release.md) and [engine test sequence](engine-tests.md) for the first milestone.

| Milestone | What it adds | Evidence to collect |
|---|---|---|
| 1 · Shared engine | Route simulated keyboard events into a test instrument with a controlled clock. Run identical tests on both systems. | Original pitch releases, pedal-up, queue overflow, Panic and stale audio rejection pass without external devices. |
| 2 · First playable | Complete the one-instrument session above. | [Runs A and B](technology-review.md#first-experiment-when-implementation-starts) on Debian and Windows 11. Record results for each system independently. |
| 3 · Layered rack | Add the second instrument, key splits, velocity response, independent levels, a shared Main mix and manual recovery. | Repeat the table above and the two-worker fault portion of run F. Save a partial rack without losing the missing sound. |
| 4 · Live controls | Add a second keyboard, scenes, shared pedal options, per-layer transpose, [Pickup](midi-learn.md), controller assignments, scene recall and Flexible mode. | Run C. Change scenes on a sustained chord, keep a bass note held on the other keyboard and repeat with a missing sound. |
| 5 · Rehearsal | Add setlists, Monitor, the monitor-only console return, flexible buses, multiple outputs and recovery drafts. | Runs D and F. Check return isolation, then rehearse with 5, 10 and 15 loaded instruments. Offer fewer layers first if needed. Confirm physical mixes when hardware is available. |
| 6 · Mixer effects | Add the [plugin-style effect editors](mixer-effects.md) and external effects. | Run G. Repeat the delay, failure and return checks with effects enabled. |

**Windows instruments get an early parallel test.** As soon as one native VST3 works, start run E. Identify the actual Windows Pianoteq build and format first. If VST3 is available, check it directly on Windows 11 and separately through a tested Debian bridge. Repeat with a Kontakt library, then the identified organ. Track activation, editor behavior, state, latency and worker independence separately. A native test instrument cannot establish that the player’s own rack is usable.

Use the [dedicated Windows PC](platforms.md#optional-local-network-testing) when available and the dual-boot laptop for comparisons on the same hardware. Leave unavailable tests pending. Keep local development and performances independent of a network connection. Windows 10, macOS, additional plugin formats, recording and backing tracks remain outside this first plan.
