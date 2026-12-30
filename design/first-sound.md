# Step 17 · From first launch to first sound

[Open the silent walkthrough](first-sound.html) · [Product design](conception.md) · [Full rack](rindra.html) · [MIDI faders](midi-learn.html#pickup)

**Proposal for review.** A keyboard player should be able to start with a laptop and one instrument, check a sustained chord, then reopen the same sound. Keep the setup optional. Offer it on first launch and make it easy to revisit from the Rack. Opening an existing project should bring up that project's device and plugin checks.

This browser preview simulates both computers, all signals and one saved rack. **Start over**, reloading and closing the tab clear the example. Nothing is installed, scanned or written to disk.

## Try one piano

1. **Output.** Leave **Built-in audio** selected. Choose **Test output** to watch the left and right channels in sequence. This optional test goes directly to Main. In the application, play a short, quiet signal only on request.
2. **Keyboard.** Choose **Stage 88** or **Upper 61**. Press a white or black key and check the note, velocity and input. Change velocity, then play another note. A note already sounding keeps its original velocity.
3. **Instrument.** Leave **Practice Piano** selected and choose **Load & play**. This fictional native instrument gives the example a short path through setup.
4. **Play & save.** Choose **Hold chord → Press pedal → Release chord**. The MIDI input bar falls while Instrument and Main remain active. Choose **Lift pedal** and check that both return to idle. **Panic** clears notes and sustain.
5. Choose a preset, set its level and name the rack. Select **Save rack**, change the sound and choose **Reopen saved**. Check the original preset and level, then play a fresh note. Try **+ Warm Pad** and adjust the second layer independently.

![The sustained C major chord keeps Instrument and Main active after the keys are released.](first-sound.png)

## Find a silent signal

For live audio, type [`meters` in the CLI](../README.md#find-a-silent-signal). See the [recorded checks](pipewire-baseline.md#live-meter-readings).

In the walkthrough, the same three meters appear on every screen. Inspect them in order while holding a fresh note. A MIDI reading alone is enough to check the keyboard before loading a sound.

| What you see | Where to look | Try in the walkthrough |
|---|---|---|
| MIDI input says Disconnected | The selected keyboard or cable | Under **Advanced**, disconnect the keyboard. Reconnect it or choose the other input. |
| MIDI input moves, Instrument stays silent | Instrument setup, missing library or sound output | Under **Advanced**, choose **Silence instrument**. Play a chord, restore the instrument and play again. |
| Instrument moves, Main stays idle | Main mute or missing output | Choose **Mute Main** while holding a chord. Unmute to hear the mix in the future app. |
| USB output is missing | The destination assigned to Main | Select USB, disconnect it under **Advanced**, then reconnect. Confirm **Restore USB 1–2**. Main stays silent until confirmation or explicit selection of another output. |
| Main shows a signal but the room is silent | The selected physical pair, interface, headphones or speakers | Revisit [Output](first-setup.png). The preview ends at the Main meter. A person must check the hardware. |

## Try a Windows instrument

In **Example system**, select **Debian** and choose **Pianoteq**. The example assumes a Windows VST3 and asks for bridge setup. Select **Simulate bridge ready** to explore the next screen. On **Windows 11** the example loads the Windows instrument directly. For **Kontakt**, try locating a missing library on each system.

These are illustrative states. The player's actual Windows Pianoteq format, activation, editor, sound and performance still need verification. A finished setup screen should take the musician to the [plugin checks](plugin-hosting.md) and report the result of a real load attempt. Keep working instruments available while a problem is resolved.

## What reopening restores

- **Rack.** The example restores the name, instrument, preset, gain and optional pad with its own level. The full [project design](project-storage.md) also covers plugin state, scenes, routing and controller mappings.
- **This computer.** The keyboard, output pair, rate, buffer and library availability stay local to the selected example system. Switch systems and back to compare. **Advanced** is available at every step. The automatic values of 48 kHz and 128 frames are examples.
- **Playing state.** Reopening clears held notes and pedal state. Physical faders follow [Pickup](midi-learn.md) when the real rack recalls its levels. Controller positions are outside the saved project.

## First playable build

[Scope and first session](first-playable.md) · [Follow one note through Rindra](signal-path.html)

Follow the [platform milestones](platforms.md#first-milestones) with one native test VST3 on Debian and Windows 11. On each system, check that the player can identify left and right, play a real keyboard and sustain pedal, open and close the plugin editor during playback, save, quit, and reopen the same sound. Repeat with a missing device and verify that no unexpected destination receives audio.

Record the actual device, driver, buffer, measured latency, interruptions and recovery in a [test run](test-run.md). Compare the player's Windows instrument on Windows 11 and through the Debian bridge separately. The interactive preview provides no performance or compatibility evidence.
