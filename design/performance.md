# Step 08 · Live performance and stability

[Product design](conception.md) · [Plugin manager study](plugin-manager.html) · [Hosting research](plugin-hosting.md) · [Audio failure study](audio-engine.html)

**Status — proposed tests, no measurements yet.** The design previews are silent. A successful walkthrough gives us a behavior to test in the future engine.

## What the player should experience

| Situation | Proposed response | What to verify |
|---|---|---|
| Rehearsal exceeds the laptop's capacity | **Agreed priority.** Offer to [load fewer layers](audio-engine.md#when-the-laptop-is-overloaded) while keeping each remaining instrument separate. | Repeat the busiest transition. Confirm the selected sounds stay unloaded and all saved scenes remain intact. |
| Some sounds are unavailable | Flexible mode advances the scene and setlist, activates available layers and lists skipped sounds. | New attacks use the new routes only. Outgoing notes and pedals finish naturally. Shared notes are not retriggered. |
| All intended sounds are unavailable | For a nonempty scene keep the current scene and setlist position and show the problem. | Preserve the existing routes. With no previous scene, show that nothing is playable. |
| The editor stops responding while audio continues | Flag the editor. Leave the sounding instance alone. Defer reopening to the musician. | Moving, closing or reopening the editor does not block audio or capture a scene command unintentionally. |
| A separately hosted instrument misses a processing deadline | Stop waiting within the audio budget. Suppress the failed path without replaying stale audio. Flag every affected sound. | Test with a deliberately delayed test instrument. Check unaffected instruments and both output mixes for gaps. Measure any extra buffering. |
| An isolated worker crashes | Keep healthy paths running where possible. Offer recovery outside the live path. | Do not reconnect the failed instrument to live outputs until its state has been restored and the musician confirms. Check other sounds sharing that worker. |
| A plugin running inside Rindra crashes | The whole host may stop. Offer a recovery copy and a way to reopen with the suspected plugin disabled. | Test restart using a disposable project. Never label an in-process plugin as crash-isolated. |
| A MIDI keyboard disconnects with its pedal down | Release that input's held notes and sustain where independent routing permits. Preserve the other keyboard. | Try the same note on both keyboards. Confirm Panic reaches retiring instruments as well as the current scene. |
| An audio output disappears | Preserve its assignment. Silence that path. Require a deliberate restore. | The console return never reaches Main. An interface loss must not unexpectedly enable laptop speakers. |

## Rehearsal sequence

Use the same song, MIDI performance, preset revisions and device configuration when comparing two runs. Change one factor at a time.

1. **Baseline.** Measure the empty rack and a native test instrument. Use an installed Zam effect to exercise effect processing and editor recall. Test the actual system settings first.
2. **Windows instruments.** Confirm the available Pianoteq plugin format. If it is VST3, compare the same Windows preset and bridge in a reference host and in Rindra. Repeat with Kontakt and a real library. Record any installation or activation blocker separately from processing failures.
3. **Normal performance.** Prepare five sounds with piano, strings, bass, pad and organ or clearly named test substitutes. Use both keyboards and independent mixes. Change scenes while holding a bass note and a sustained piano chord. Play the same pitch again before releasing the pedal.
4. **Peak overlap.** Test 10 and 15 loaded instruments. Log how many process audio simultaneously. Measure the instant two prepared Kontakt sounds overlap, including old tails, new notes and effects. Check memory before and during overlap. An unloaded backup cannot count as ready.
5. **Repeat and disrupt.** Repeat the transition 100 times as an initial stress test, then run a full rehearsal. Use controlled test plugins for crashes and stalls. Recheck editor activity, MIDI reconnection and recovery of saved settings. Repeat with the actual interface when available.

## Record for each run

| Measure | How to interpret it |
|---|---|
| Actual sample rate, buffer and backend | At 48 kHz, a 128-frame processing period is about 2.67 ms. It is one part of the path. Compare 64, 128 and 256 frames where supported. |
| Key-to-sound latency | Time the physical key action and audio onset on a common clock when instrumentation permits. Report median, 95th percentile and worst observed delay. Label internal timing separately. |
| Audio stability | Count missed deadlines, audio dropouts, stuck notes, repeated attacks and interruptions during switches. Inspect worst-case callback time and available margin. |
| Resource use | Record CPU peaks and memory for the host and helper processes, sample loading and swap activity. Keep loaded and actively playing instrument counts separate. |
| Recovery | Record the affected sounds, whether unaffected outputs continued and whether intervention was needed. Check restored presets after a full restart. |

The initial live target is zero audible interruptions, missed deadlines, stuck notes and unintended route changes during normal rehearsal. Aim for less than 10 ms measured key-to-sound latency on a suitable low-latency setup. Keep a stable higher-buffer configuration available if the lower setting fails. Report an unmeasured result as unknown.

## Flexible mode · Acceptance cases

- With piano ready and strings missing, activate piano plus pad. Display **2 of 3 active** and name the skipped strings. When only pad is ready, the same scene still activates with one layer.
- A working Kontakt patch must remain eligible even if a different patch has missing samples. Keep missing layers in the project so saving a partial performance never deletes their settings.
- If the organ is missing in Organ & Bass, keep the bass. Show the lower keyboard has no new destination. Route pedal-up to the outgoing piano. Verify no stuck notes and no surprise piano fallback.
- The starting recovery policy keeps the active layer list stable until the player explicitly applies recovered layers or selects the scene again. Only subsequent attacks trigger the added layers.
- Apply the same scenarios on both proposed targets in the [platform plan](platforms.md).
