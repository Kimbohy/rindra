# rindra

A free, open-source instrument rack for MIDI keyboard players. Play one sound or layer several, change scenes without losing sustained notes and control independent stage mixes. Debian is the reference system. Windows 11 x64 is the second development target.

**Status · Playable command-line preview.** Play native VST3 instruments or a built-in sine sound from MIDI keyboards. [Switch scenes](#switch-scenes) while holding notes. Send [independent mixes](#assign-stereo-output-pairs) to separate stereo pairs on one device and add a [private console return](#monitor-the-console-return). Each plugin instance runs in its own worker. [Save and reopen racks](#save-and-reopen-a-rack) and retry individual failed instruments. Debian uses ALSA and PipeWire. The Rust code passed a Windows x64 target check on Linux with native SQLite compilation bypassed. Physical keyboard tests, Windows execution, plugin editors and the graphical interface are still ahead.

## Find native VST3 plugins

Build the application and its companion `rindra-worker` together. Keep them in the same directory. The Linux worker requires libxcb1-dev. Use the [native build prerequisites](design/build-and-release.md#native-setup-when-needed) for the combined build.

```sh
cargo build --locked --workspace --release --all-features
./target/release/rindra scan
./target/release/rindra scan /usr/lib/vst3/ZamEQ2.vst3
```

With no paths, Rindra searches `~/.vst3`, `/usr/local/lib/vst3` and `/usr/lib/vst3` on Linux. On Windows it looks in the shared and per-user VST3 folders. Pass one or more folders or bundles to check only those paths. Each invocation scans afresh.

Use trusted plugins. A separate process contains crashes and hangs, but runs with your account's permissions. Each bundle gets a ten-second deadline. The scan continues after failures and returns a nonzero exit code if anything failed. It reports the factory's audio classes, vendor, version, categories and IDs. A listing alone cannot establish that a sound plays.

## Test one VST3 without speakers

```sh
./target/release/rindra probe /usr/lib/vst3/ZamVerb.vst3
./target/release/rindra probe 'BUNDLE.vst3' 'CLASS_ID'
```

Use the 32-digit class ID from `scan` if the bundle exports several audio classes. Rindra checks the current factory, then loads the exact class in a new worker with a 30-second deadline. The worker renders one second at 48 kHz in 128-frame blocks using the default sound. It sends a note to instruments or an impulse to effects. No audio device opens.

The report shows active channels, MIDI and pedal mapping, editor availability, reported latency, peak level and the first sample above the detection threshold. Silence, invalid samples and failed loads return an error. An instrument may require a library or preset before it can produce sound. A successful probe leaves editor behavior, sustain response and live timing to be verified separately.

See the [Debian plugin results and crash test](design/vst3-baseline.md) for the two native instruments, tested effects and known failures.

## Play with a keyboard

Build with both features after setting up the [native dependencies](design/build-and-release.md#native-setup-when-needed). On Windows use `target\release\rindra.exe` in PowerShell.

```sh
cargo build --locked --workspace --release --all-features
./target/release/rindra inputs
./target/release/rindra outputs
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --frames 128
```

Replace the quoted IDs with the ones from the lists. Start at low volume. While playing, type [`meters`](#find-a-silent-signal) to check the signal path. For two keyboards, put both input IDs after the output ID. Without a plugin each input gets a separate 32-voice sine instrument with velocity and channel-specific sustain. Omit `--frames` in sine mode for the device default. Play the same note on both keyboards and release just one to hear the other continue.

### Find a silent signal

Hold a note and type **`meters`** during playback. The command prints one snapshot. Type it again after each change. In this example, Monitor carries the note while Main is muted.

```text
Meters · last MIDI message within 1 s · stereo peaks over up to 200 ms
MIDI 1 · Ch 1 · note on 69 · velocity 127
Instrument 1 · input 1 · L -32.0 dBFS · R -32.0 dBFS
Output main · pair 1 (channels 1–2) · muted · silent
Output monitor · pair 2 (channels 3–4) · L -32.0 dBFS · R -32.0 dBFS
```

| Reading | What to check |
|---|---|
| **MIDI** shows `idle` | Play a fresh note. Each input shows its latest note, sustain or CC message for one second. A held or sustained note can keep sounding after that. For `disconnected`, check the port and restart with the current input ID. |
| **Instrument** shows `silent` | Check the selected scene, keyboard, key and velocity ranges and patch. The meter reads the instrument before its sends. For an offline VST3, check the error and use `retry N` after fixing the cause. |
| **Output** shows `silent` | Type `mix` and check sends and master levels. For a muted Main, use `master main unmute`. An unassigned Main needs an [output pair](#assign-stereo-output-pairs) at launch. |
| **Output** has a level but the room is silent | Check the pair number, device, physical connections and listening level. The meter ends at the samples Rindra sends to the device. |

Left and right peaks are in dBFS, decibels relative to digital full scale. A reading closer to zero is louder. `limited` means the preview reduced at least one sample to its output ceiling of ±0.25 (about −12 dBFS). Lower the sends or master if you see it. A single block can show a fading level as a mute takes effect. If the player has no recent audio block, try `meters` again.

### Ask an assistant to inspect a live session

On Linux, an optional local MCP server lets an assistant answer questions like “Why is there sound in Monitor but no sound on Main?” It exposes one read-only tool, `rindra_status`. The assistant cannot change levels, play notes, load plugins, save files or stop the player through this tool.

**Check what you share first.** During ordinary playback, type `status` to preview the [session data](design/ai-control.md#session-snapshot). It includes recent MIDI messages, instrument settings, scene membership, bus names, levels and meter readings. It excludes audio samples, device IDs, paths and plugin state. Other processes running as your user can read the shared socket. Your assistant may send tool results to its provider. Use a trusted local client and model to keep the interaction offline.

1. Use the [combined release build](#find-native-vst3-plugins). Start the player with `--inspect` added to your usual options.

   ```sh
   ./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --frames 128 --inspect
   ```

2. Leave the player running. Find the line starting with `Read-only inspection · rindra-mcp`. In your assistant's **stdio MCP server** settings, use the absolute path to `target/release/rindra-mcp` as the command. Pass the socket path printed by this player as its only argument. For clients using `mcpServers`, replace both example paths below.

   ```json
   {
     "mcpServers": {
       "rindra": {
         "command": "/path/to/rindra/target/release/rindra-mcp",
         "args": ["/tmp/rindra-EXAMPLE/status.sock"]
       }
     }
   }
   ```

3. Hold a note and ask the assistant to call `rindra_status` and trace the signal. If the reading is unavailable, play a fresh note and ask again. Use `meters` in Rindra to compare.
4. Type `inspect off` in Rindra to stop sharing while you keep playing. Disconnecting the assistant leaves playback running. Each new launch starts with sharing disabled unless you specify `--inspect` again. Each enabled session has its own socket path.

See the [AI setup plan](design/ai-control.md) for permission modes and future editing controls. You can use Rindra without an assistant or account.

### Play one or more VST3 instruments

Use the complete paths from `scan`. Start with one instrument or layer two sounds on the same keyboard. In this example the strings join gradually from velocity 80 to 110.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --vst3 '/path/to/Piano.vst3'
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --frames 128 \
  --vst3 '/path/to/Piano.vst3' --gain -12 \
  --vst3 '/path/to/Strings.vst3' --gain -18 --velocity 80 127 --velocity-ramp 110
```

Each `--vst3` starts a new layer with its own settings. Up to 16 instances can be requested. The practical limit depends on available CPU, memory and the plugins. Use native builds for the current OS.

| Layer option | Meaning | Default |
|---|---|---|
| `--input N` | Select a note input by position in the command, starting at 1. Inputs can also supply sustain, faders, [scene buttons](#switch-scenes-with-midi-buttons) or [Panic](#assign-a-panic-button). You can reserve the last input for [MIDI Learn](#learn-a-main-fader). | 1 |
| `--pedal SOURCE` | Follow the layer's `own` input, select input N or choose `off` to ignore sustain | `own` |
| `--pedal-entry MODE` | On scene entry or retry, follow a held pedal (`immediate`) or wait for a new press (`next`) | `immediate` |
| `--class ID` | Select the exact audio class from `scan`. | Required for multi-class bundles |
| `--preset FILE.vstpreset` | Import a matching VST3 preset before playback. | Plugin default |
| `--gain DB` | Initial Main and Monitor sends, from −60 to 0 dB | −18 dB |
| `--main-fader INPUT CHANNEL CC FROM_DB TO_DB` | [Control this layer's Main send](#control-main-with-a-midi-fader) with an absolute MIDI knob or fader | Unassigned |
| `--keys MIN MAX` | Inclusive physical MIDI note numbers, before transpose | 0 to 127 |
| `--velocity MIN MAX` | Inclusive attack range from 1 to 127 | 1 to 127 |
| `--velocity-curve CURVE` | Choose `linear`, `soft`, `hard` or `fixed N` with N from 1 to 127 | `linear` |
| `--velocity-ramp END` | Bring in a layer gradually from its minimum to END | Immediate |
| `--layer-transpose MODE` | Follow `global`, bypass with `off`, or set a fixed shift from −48 to 48 semitones | `global` |

VST3 mode requests 128 frames by default. Each instrument receives all channels of its assigned input, using the plugin's MIDI controller mappings for sustain. The mixer uses the first pair of the plugin's first active output bus or duplicates a mono output. Unavailable layers stay silent and keep their instrument numbers. A new rack needs at least one working instrument to start. An existing rack can open with every instrument offline. The player stays available for retries if the last running worker fails.

See the [three-instrument test](design/live-vst3.md) for a reproducible Linux setup using virtual MIDI and audio, including simulated worker failures.

### Switch scenes

Repeat `--scene` once per scene. List the instruments by their order on the command line, starting at 1. This example starts with piano and bass. The second scene replaces the piano with an organ and keeps the same bass.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --vst3 '/path/to/Piano.vst3' --keys 60 127 \
  --vst3 '/path/to/Organ.vst3' --keys 60 127 \
  --vst3 '/path/to/Bass.vst3' --keys 0 59 \
  --scene 1,3 --scene 2,3
```

Hold a chord and a bass note, then type **`scene 2`**. The piano chord continues until you release the keys and pedal. New upper notes play the organ. The bass keeps playing without another attack. Type `scenes` to see the selected scene and `scene 1` to go back.

- All working instruments keep running so that release tails can finish. A switch takes effect at an audio block boundary. If some instruments are offline, Rindra lists the skipped numbers. If none in the destination are ready, it keeps the previous scene. Use `retry N` for an offline instrument and play fresh notes.
- By default each scene remembers the direct Main levels and mutes of its members. For example, set `send 3 main -24` in scene 2 and switch back to hear scene 1's bass level. A shared instrument's new level also affects any notes still sounding on it. Masters, groups, Monitor sends and the console return are shared.
- Switching applies the incoming [scene settings](#configure-scene-recall), cancels pending Learn and rearms Pickup. MIDI faders affect only the selected instruments. Selecting the current scene again leaves the performance alone.
- A [saved rack](#save-and-reopen-a-rack) opens on scene 1. Omit `--scene` to use the saved list, or all instruments if the rack has no scenes. Giving new `--scene` options replaces the list and resets the per-scene preferences for this launch. The global starting transpose stays in place. A startup `--send N main DB` edit applies to every scene containing instrument N.

### Switch scenes with MIDI buttons

Set the pedal or button to send a **momentary CC**. You can [learn the button while playing](#learn-a-scene-button) or specify its CC at launch. Use `--scene-cc INPUT CHANNEL CC next|previous|N` once per button. Here the keyboard is input 1. A foot controller on input 2 sends CCs 80, 81 and 82 on channel 16 for Next, Previous and a jump to scene 1.

```sh
./target/release/rindra play 'OUTPUT_ID' 'KEYBOARD_ID' 'FOOT_ID' \
  --vst3 '/path/to/Piano.vst3' --vst3 '/path/to/Organ.vst3' \
  --scene 1 --scene 1,2 --scene 2 \
  --scene-cc 2 16 80 next --scene-cc 2 16 81 previous --scene-cc 2 16 82 1
```

- A value of 64–127 triggers one press. Send 0–63 to release before pressing again. Repeated down messages have no effect. Next stops at the last scene and Previous stops at the first.
- Each press uses the same rules as `scene N`. Two quick presses run in order. If a destination has no ready instruments, the current scene stays selected and the next press of that button tries again.
- For a button on the keyboard, use input 1 and omit the extra ID. Choose channel 1–16 and CC 0–119 except sustain (64). Each input, channel and CC combination can have one scene action. It cannot also trigger Panic or control a Main fader.
- Type `scenes` to review the assignments. [Saving](#save-and-reopen-a-rack) keeps them. Reopen with the same inputs in order, including a dedicated foot controller. Omit `--controller` for an assigned input.
- On reopen, omit `--scene-cc` to keep the saved scene buttons, supply the complete replacement list or use `--scene-cc off` to clear them. Omit unused trailing input IDs. The assigned input positions must stay consecutive. If you replace the scene list, check that every direct button still points to the intended scene number.

### Learn a scene button

Open a rack with scenes. For a button on an existing keyboard, start playing as usual. For an extra foot controller with no assignments yet, list it last and give its input position with `--controller N`.

```sh
./target/release/rindra play 'OUTPUT_ID' 'KEYBOARD_ID' 'FOOT_ID' \
  --controller 2 --vst3 '/path/to/Piano.vst3' --vst3 '/path/to/Organ.vst3' \
  --scene 1 --scene 1,2 --scene 2
```

1. Type **`learn scene next`** to advance or `learn scene previous` to go back. To jump directly to scene 3, type `learn scene 3`.
2. Press the button once. If it's already down, release it first. Check the input, channel, CC, existing assignments and proposed action. Type `mix` to repeat the preview.
3. Type **`learn confirm`** for a free button. If the control is already assigned, **`learn replace`** removes its previous scene action or **all Main fader links on that control**. Use `learn cancel` to leave assignments unchanged.
4. Release the button if still down, then press it again to switch. Type `scenes` to check the assignments. [Save the rack](#save-and-reopen-a-rack) and reopen with both IDs in order, omitting `--controller 2`.

The captured press never switches scenes. Keep playing notes and sustain during review. Fader levels stay put. Other mapped buttons remain live, and a successful scene change or loss of the selected controller cancels Learn. Saving during review keeps the previous assignments.

### Assign a Panic button

**Panic silences the instruments on the next audio block.** It clears held and sustained notes, including sounds left over from earlier scenes. It also drops pending attacks and cancels earlier scene changes still waiting to play. The selected scene, live transpose, mix and output pairs stay in place. The private console return stays audible. You can always type `panic` or `p`.

1. Set a button or footswitch to send a momentary CC. Use channel 1–16 and CC 0–119 except 64, which is reserved for sustain. For a new controller, use [the same startup steps as scene Learn](#learn-a-scene-button). Panic works without a scene list.
2. Type **`learn panic`**, then press the button. Check the input, channel and CC. Use **`learn confirm`** for an unused control. To remove a previous scene action or all Main fader links on that control, use `learn replace`. Use `learn cancel` to keep them.
3. Release the button, play a chord and press it again. A value of 64–127 fires once. A new note can sound while the button is held. Send 0–63 to rearm it.
4. Type `scenes` to check the assignments. [Save the rack](#save-and-reopen-a-rack) to keep them. Assigned Panic buttons work throughout Learn, including while you review another control. Learn cannot take them over.

If you know the CC, you can assign it at launch. This example uses input 2, channel 16 and CC 83.

```sh
./target/release/rindra play 'OUTPUT_ID' 'KEYBOARD_ID' 'FOOT_ID' \
  --vst3 '/path/to/Piano.vst3' --panic-cc 2 16 83
```

Omit `--panic-cc` to keep saved Panic buttons. Repeat it for the complete replacement list or use `--panic-cc off` to clear just the Panic buttons. Omit unused trailing input IDs. To repurpose a Panic button with Learn, clear it at launch first.

### Configure scene recall

Set the global starting pitch with `--start-transpose N` in semitones from −48 to 48. It defaults to zero. Each scene can override that pitch and decide independently what to remember when you return. This example uses the [three-instrument setup](#switch-scenes).

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --vst3 '/path/to/Piano.vst3' --keys 60 127 \
  --vst3 '/path/to/Organ.vst3' --keys 60 127 \
  --vst3 '/path/to/Bass.vst3' --keys 0 59 \
  --scene 1,3 --scene 2,3 --start-transpose -2 \
  --scene-setting 1 remember-transpose on \
  --scene-setting 2 start 0 \
  --scene-setting 2 remember-main off
```

Scene 1 opens two semitones down. Type `transpose 5` and switch to scene 2, which starts at concert pitch. Returning to scene 1 brings back +5 for fresh notes. Reopening the saved rack starts at −2 again.

During playback, type `scenes` to review the settings. Use `scene N SETTING VALUE` to edit a scene without selecting it. Edits leave the current performance alone.

| Example command | Effect on entry | Default |
|---|---|---|
| `scene 2 start 3` | Start three semitones up. Use `global` to follow the rack or `0` for concert pitch. | `global` |
| `scene 2 remember-main off` | Restore saved direct Main levels and mutes. With `on`, restore the last levels used in that scene. | `on` |
| `scene 2 remember-transpose on` | Restore the last live shift during this show. With `off`, use the configured starting pitch. | `off` |

Turning off a recall option clears that part of a previous visit. If Main recall is off, [save the rack](#save-and-reopen-a-rack) and wait for **Saved rack** before leaving to keep an intentional level change. A failed save leaves the previous saved levels intact. Temporary `transpose` commands never change the saved starting pitch.

### Split a keyboard

Put `--keys` after the instrument it controls. This example plays bass up to B3 (59) and piano from middle C (60). The strings join the piano at velocity 80.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --vst3 '/path/to/Bass.vst3' --keys 0 59 \
  --vst3 '/path/to/Piano.vst3' --keys 60 127 \
  --vst3 '/path/to/Strings.vst3' --keys 60 127 --velocity 80 127
```

Both endpoints count. Use `--keys 60 60` for a single key. Overlapping ranges play every layer whose velocity range also matches. A gap leaves those keys silent. Check the input, keys and velocity printed for each layer at startup.

### Shape velocity per layer

In the [piano and strings example](#play-one-or-more-vst3-instruments), a strike at 79 plays only piano. At 80 the strings receive 1. At 90 the piano receives 90 and the strings receive 37. At 110 and above both receive the played velocity. Omit `--velocity-ramp 110` for an immediate entry at 80.

Each layer first checks the original key and velocity. For gradual entry, choose `1 < MIN < END ≤ MAX`. Rindra applies the [curve](design/velocity.md#routing-and-response) after the ramp. `linear` leaves the result unchanged, `soft` raises intermediate velocities and `hard` lowers them. Use `--velocity-curve fixed 96` to send 96 on every accepted strike. Fixed cannot use a ramp.

Set these options at startup. Saving and retrying a layer keep its response. Only attacks change. A Note On with velocity zero still releases the original note.

Hold B3, type `transpose 12` and release B3. The original bass note stops. The next B3 plays bass an octave higher. The split stays on the same physical keys. Set ranges when defining layers with `--vst3`. After you [save the rack](#save-and-reopen-a-rack), `--rack` loads those ranges as saved.

### Transpose individual layers

To change the piano’s key during a song while keeping the organ at concert pitch and the bass an octave lower, set each layer’s mode at startup.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --vst3 '/path/to/Piano.vst3' \
  --vst3 '/path/to/Organ.vst3' --layer-transpose off \
  --vst3 '/path/to/Bass.vst3' --layer-transpose -12
```

Type `transpose 2` while playing. The next middle C (60) sends D4 (62) to piano, C4 (60) to organ and C3 (48) to bass. The numeric setting replaces the global shift. Type `transpose 0` to reset the piano.

Rindra checks physical keys and velocity before applying each shift. A pitch outside MIDI 0–127 skips only that layer. Held notes release at their original pitches. Saved modes survive reopening and worker retry. On a scene change, layers in global mode follow the incoming [transpose settings](#configure-scene-recall).

Check the instrument’s tuning before performing. Rindra now handles a [sample rate issue in Nekobi 1.1.0 on Linux](design/live-vst3.md#nekobi-sample-rate-setup). It played in tune at 44.1 and 48 kHz in our tests. No transpose adjustment is needed.

### Share a sustain pedal

To play piano on one keyboard and organ on another with a single sustain pedal, select the piano input for the organ's pedal. In this example the bass ignores both pedals.

```sh
./target/release/rindra play 'OUTPUT_ID' 'STAGE_ID' 'UPPER_ID' \
  --vst3 '/path/to/Piano.vst3' --input 1 \
  --vst3 '/path/to/Organ.vst3' --input 2 --pedal 1 --pedal-entry next \
  --vst3 '/path/to/Bass.vst3' --input 2 --keys 0 47 --pedal off
```

The organ gets notes from Upper and sustain (CC64) from Stage on the matching MIDI channel. A pedal on Stage channel 1 affects Upper channel 1 only. A separate MIDI pedal controller can occupy an input position of its own. Check the plugin's sustain mapping and test the sound before a performance.

If a layer enters a scene or a worker rejoins while its pedal is down, `immediate` sends the held state before the first new note. With `next`, lift the pedal and press it again. Neither mode replays old notes. Losing the pedal input releases its sustain on the other keyboard and leaves physically held keys there playing. See the [recovery checks](design/live-vst3.md#shared-sustain-after-retry).

### Mix instruments and monitors

By default, Rindra plays `main` on the first stereo pair. Use `--mix monitor` to hear the independent monitor balance on that pair. You can edit both mixes while listening to either one. This example creates a headphone mix for the built-in sine instrument.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --bus monitor phones --send 1 phones -12 --mix phones
```

Hold a note and type `send 1 phones -24`, then `master phones mute` and `master phones unmute`. Type `mix` to see output assignments and fader settings. Type [`meters`](#find-a-silent-signal) to check the resulting audio.

To control two instruments together on Main, route them through a group. Removing their direct sends to Main avoids hearing each instrument twice. Their Monitor sends stay independent.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' \
  --vst3 '/path/to/Piano.vst3' --vst3 '/path/to/Strings.vst3' \
  --bus group keys --send 1 main off --send 2 main off \
  --send 1 keys -12 --send 2 keys -18 --send keys main 0 \
  --master keys -6 --send 2 monitor -24
```

Mixer setup options apply in order after Rindra creates or loads the rack.

- `--bus` takes a type (`group`, `monitor` or `output`) and a unique name. Start with a letter and use letters, digits, hyphens or underscores. Names are case-sensitive. New buses have no sends.
- `--send SOURCE BUS DB` adds a route or changes its level. Use instrument numbers starting at 1 in layer order (keyboard order for sine) or a group name. Each send has its own level. Use `off` to remove a route. The reserved source `return` can feed monitors only.
- `--master BUS DB` sets the level of the whole bus. For masters and sends, use −60 through 0 dB, or `mute` and `unmute` on existing controls. Changing a muted level leaves it muted.
- `--mix NAME` plays a single output or monitor on pair 1. Groups feed other buses and cannot be selected directly.

### Control Main with a MIDI fader

You can [learn a control during playback](#learn-a-main-fader) or specify a known assignment at launch. This example adjusts two instruments in opposite directions. Here both layers get notes from input 1. A separate controller on input 2 sends CC 21 on channel 1.

```sh
./target/release/rindra play 'OUTPUT_ID' 'KEYS_ID' 'CONTROLLER_ID' \
  --vst3 '/path/to/Piano.vst3' --gain -18 --main-fader 2 1 21 -24 0 \
  --vst3 '/path/to/Strings.vst3' --gain -14 --main-fader 2 1 21 0 -24
```

Type `mix` to see the physical position and each layer's **Pickup** marker. Start high and move down. The strings pick up at 74 and the piano at 32. Reaching or crossing a marker leaves the level unchanged. Further movement adjusts that layer. Turning the control up eventually brings the piano to 0 dB and the strings to −24 dB. Monitor keeps its original levels.

- For a knob on the playing keyboard, use just one input ID and set the first fader argument to 1. Use channels 1–16 and CC 0–119 except 64, which is reserved for sustain.
- The last two numbers set the levels at positions 0 and 127. Choose different values between −60 and 0 dB. Each layer can have one assignment and needs a direct send to Main.
- A command such as `send 1 main -12` updates that layer's marker. A level outside the assigned range stays put until you set it back inside the range. Muting keeps the fader active so you can adjust a level before unmuting.
- Saving keeps the assignments and accepted levels. Reopening starts with unknown physical positions. Check the [recorded example](design/live-vst3.md#main-fader-pickup) for the measured effect.

### Learn a Main fader

While playing, type **`learn 1`** and press Enter. Move an absolute MIDI knob or fader. Rindra shows the first eligible input, channel and CC number, the position, any linked instruments and the proposed range for instrument 1. Check the preview before choosing an action.

| Command | Effect |
|---|---|
| `learn confirm` | Assign the control to this instrument and **keep** its other linked instruments. |
| `learn replace` | Assign it to this instrument and **unlink** every other instrument from this control. |
| `learn cancel` | Leave all assignments in place. Use this if you moved the wrong control. |

Learning a fader requires a direct send to Main. Each instrument can have one assignment, so either confirmation command replaces its previous control. To link a second instrument in reverse, type `learn 2 0 -24`, move the same fader and type `learn confirm`. The two numbers set dB at positions 0 and 127. Omitting them keeps that instrument's range or starts a new assignment at −24 to 0 dB.

During Learn, physical faders leave mixer levels unchanged. Notes, sustain and console edits still work. Type `mix` to review the current position and links. Moving a different control leaves the first selection in place. Changing scenes or losing the selected input cancels Learn. Once Learn ends, moved controls use Pickup at the current levels. Use CC 0–119 except sustain (64) and assigned buttons. [Scene buttons](#switch-scenes-with-midi-buttons) and [Panic](#assign-a-panic-button) stay active during fader Learn. Set the fader to absolute mode first.

Every open input can supply a fader. For a separate controller with no assignments yet, list it last and give its position with `--controller N` when creating or reopening a VST3 rack.

```sh
./target/release/rindra play 'OUTPUT_ID' 'KEYS_ID' 'CONTROLLER_ID' \
  --controller 2 --vst3 '/path/to/Piano.vst3' --vst3 '/path/to/Strings.vst3'
```

Save at any point. Only confirmed assignments and accepted levels enter the rack. Once the extra input has a saved assignment, reopen with both IDs in order and omit `--controller 2`. A change that would leave a gap in the saved input order is rejected. Sine instruments support Learn for the current session.

### Assign stereo output pairs

Run `rindra outputs` to find a device with at least four channels. Pair 1 uses channels 1–2, pair 2 uses 3–4, and so on. Check the actual sockets at low volume. A headphone socket that mirrors the first pair carries the same signal.

```sh
./target/release/rindra check 'OUTPUT_ID' --pair 1 --tone
./target/release/rindra check 'OUTPUT_ID' --pair 2 --tone
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --frames 128 \
  --pair 1 main --pair 2 monitor --send 1 monitor -12
```

Hold a note and type `master main mute`. Only Monitor should keep playing. Type `master main unmute` to restore Main. The same pair options work with VST3 instruments and `--rack`.

Each `--pair N MIX` assigns one output or monitor to one stereo pair for this launch. **Only the pairs you list play audio.** For example, `--pair 2 monitor` leaves pair 1 silent. Rindra rejects repeated pairs, repeated mixes, unavailable pairs and combinations of `--pair` with `--mix`. A single leftover channel stays silent.

If the device disappears, playback stops. Run `rindra outputs` again, check the new connections and restart with the chosen ID and assignments. To swap the two mixes, use `--pair 2 main --pair 1 monitor`. Simultaneous playback across separate devices is still pending.

### Monitor the console return

Capture starts **off on every launch**, including when you reopen a rack with a saved return send. To hear the band in headphones, check that the monitor pair feeds only the headphones. Start at low volume. This example sends Main to outputs 1–2 and Monitor to 3–4.

```sh
./target/release/rindra audio-inputs
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --frames 256 \
  --pair 1 main --pair 2 monitor \
  --return 'AUDIO_ID' --send return monitor -18
```

Use the console's ID from `audio-inputs` for `AUDIO_ID`. The keyboard's `INPUT_ID` comes from `inputs`. Choose an audio input at the output's sample rate. Rindra takes channels 1–2 by default or copies a mono input to both sides. Add `--return-pair 2` for input channels 3–4. With only one stereo output wired to headphones, replace both output assignments with `--mix monitor`.

The return needs a send to at least one assigned monitor. It cannot feed Main, groups or other public outputs. Type `send return monitor mute` to silence that send and `send return monitor unmute` to restore it. Muting leaves capture open. Panic clears the instruments and leaves the return audible. Quit to close the input.

If the input goes offline, instruments keep playing. Check the connection and type `retry return` to reopen the same ID. A different ID requires a new launch. See the [recorded isolation test](design/pipewire-baseline.md#monitor-only-console-return) for buffer settings and limitations.

### Save and reopen a rack

While playing VST3 instruments, type **save Sunday Session.rindra** and press Enter. Use the path as written, without shell quotes. Wait for **Saved rack**. Each save creates a new file. Choose a different name to keep another version.

To reopen it, provide the local output and all inputs used by the saved notes, pedals, faders and buttons in their original order. Use the usual plugin folders or specify one or more trusted locations by repeating the search option.

```sh
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --rack 'Sunday Session.rindra'
./target/release/rindra play 'OUTPUT_ID' 'INPUT_ID' --rack 'Sunday Session.rindra' --plugins '/path/to/instruments'
```

The rack stores each prepared patch, input position, key and velocity ranges, velocity response, layer transpose mode, pedal settings and MIDI fader assignment. It includes all buses and sends, the current scene’s Main edits and the levels and mutes remembered for other scenes. Saving creates a new file and leaves the original intact. Racks with Panic buttons use schema 11. Racks with scene buttons alone use schema 10. Earlier racks open with no buttons assigned. Without buttons, explicit starting pitch or scene preferences use schema 9, a scene list alone uses schema 8 and an ordinary rack uses schema 7.

Racks from schemas 1–6 open with no MIDI fader assignments. Schemas 1–5 follow each layer's own pedal immediately. Schemas 1–4 keep their velocity ranges and use immediate linear response. Layers from schemas 1–3 follow global transpose. Schemas 1 and 2 use the full keyboard. Schema 1 gains become independent Main and Monitor sends.

On open, scene 1 uses its configured starting pitch. Schemas 1–8 start at zero, remember Main levels and discard temporary transpose on a scene change. Device IDs, buffer size, plugin locations, output assignments and the console input selection stay local. Load only trusted racks and presets. Plugin state is vendor data and may reference private paths, libraries or licensed content. The plugin and its libraries must be installed separately.

Rindra checks the class ID, vendor and version. A missing or ambiguous match stays offline. An offline layer keeps its saved patch when you save a copy. A new layer without a successful patch capture prevents saving the rack. Check the reported instrument, restore its bundle and retry it. An instrument that cannot capture state may still play. The preview captures patches during preparation and has no live editor, automatic drafts or overwrite command. See the [storage limits and verification](design/project-storage.md#implemented-rack-snapshots).

### During playback

Type a command and press Enter. Live changes to existing sends and masters ramp over one audio block. Add or remove routes at startup.

| Command | Result |
|---|---|
| `scenes` | List scenes, their instruments, recall settings, the current selection and MIDI buttons. |
| `scene 2` | [Switch to scene 2](#switch-scenes) for new notes. Held keys and sustain keep their original releases. |
| `scene 2 remember-main off` | [Edit scene settings](#configure-scene-recall) without switching. This example restores saved Main levels on return. |
| `meters` | [Check the signal path](#find-a-silent-signal) from each MIDI input through the instruments to the assigned outputs. |
| `status` | Print one [JSON snapshot](design/ai-control.md#session-snapshot) of the current setup and readings. This works locally without an assistant. |
| `inspect off` | On Linux, revoke [read-only sharing](#ask-an-assistant-to-inspect-a-live-session) for this session. |
| `mix` | List output pairs, bus masters, sends, mute states, MIDI positions, Pickup markers and console status. An open return shows its source, rate, buffer resets and input xruns. |
| `learn scene next` | [Learn a momentary scene button](#learn-a-scene-button). Use `previous` or a scene number for other actions. |
| `learn panic` | [Assign a Panic button](#assign-a-panic-button). Press it once, review, confirm and release. |
| `learn N [FROM_DB TO_DB]` | [Learn a MIDI fader](#learn-a-main-fader) for instrument N on Main. Review the result, then use `learn confirm`, `learn replace` or `learn cancel`. |
| `retry return` | Reopen the console input chosen at launch after an input failure. |
| `send 2 monitor -24` | Set instrument 2's Monitor send to −24 dB. A group name can replace the instrument number. |
| `master main mute` | Silence Main. Use `master main unmute` to restore it. Both `send` and `master` accept a level, `mute` or `unmute`. |
| `save FILE.rindra` | Write and verify a new VST3 rack in the background. |
| `retry 2` | Reload offline instrument 2. Wait for the rejoin message and play a fresh note. Only one retry runs at a time. |
| `transpose 2` | Raise new notes on layers that follow global transpose by two semitones. Use −48 through 48, or 0 to reset. Held keys keep their original releases. |
| `panic` or `p` | Clear sounding notes, pedals and pending attacks on the next render block. Cancel earlier scene changes still pending. |
| `quit` or `q` | Stop playback. Closing standard input also ends the session. |

The preview supports audio callbacks up to 8,192 frames. It timestamps MIDI on arrival and maps the preceding block of events into the next buffer. This preserves note spacing within the block and adds buffering. Actual key-to-sound latency remains unmeasured. VST3 processing adds a fixed delay of `--frames` samples (2.67 ms at 48 kHz and 128 frames). Plugin-reported latency is displayed separately and is currently uncompensated. A larger callback than the prepared size stops playback. Try increasing `--frames` if a device needs larger buffers or a worker repeatedly misses its deadline. Panic reloads each captured patch. If capture was unavailable, it tries the original preset or plugin default. A slow reload can leave a layer muted. Use the retry command to recover it.

Without a physical keyboard on Debian, run `./scripts/check-pipewire.sh --play` after the combined release build. The [two-keyboard test](design/pipewire-baseline.md#midi-to-audio-on-two-virtual-keyboards) records a virtual output and checks the notes, velocity and silence. It also compares [eight meter readings](design/pipewire-baseline.md#live-meter-readings) with the recorded peaks.

## Run the offline session

From this directory with Rust 2024 support, run the example and tests. The core has no third-party dependencies.

```sh
cargo run --locked --example first_session
cargo test --locked --workspace
```

The [example](crates/rindra-core/examples/first_session.rs) prints eight messages. Two simulated keyboards play C4. When the piano is transposed, its original release still goes to note 60. The next strike goes to 62. The bass keeps its own octave shift. This demonstration is silent.

To check the [offline stereo mixer](design/audio-routing.md#offline-mixer-in-rindra-core), run `cargo test --locked -p rindra-core --test mixer --test buses`. The tests use simulated instruments, groups and a private console return.

## Check MIDI inputs without sound

On Debian the `midi` feature uses the ALSA sequencer and needs pkgconf and libasound2-dev to build. Windows uses WinMM. Run these commands with IDs from the current list.

```sh
cargo build --locked --release --features midi
./target/release/rindra inputs
./target/release/rindra monitor 'INPUT_ID' 'SECOND_ID'
```

Select one to eight different ports. The monitor shows attacks, releases, velocity and sustain (CC64) on all 16 channels. Press Ctrl+C to stop. IDs can change when devices reconnect. Rindra polls port IDs and names every 100 ms and stops a missing or overloaded input independently. Re-run the command with fresh IDs to reconnect. A quick unplug and return with the same identity between polls can go undetected.

On Linux, `cargo test --locked -p rindra --features midi -- --ignored two_virtual_keyboards` exercises two temporary ALSA ports and removes them during capture.

## Native audio preview

Enable the optional `audio` feature to use CPAL. On Debian the build needs pkgconf, ALSA and PipeWire development files and libclang. See the [Debian package list and Windows build tools](design/build-and-release.md#native-setup-when-needed).

```sh
cargo build --locked --release --features audio
./target/release/rindra outputs
```

This lists output names, default formats and exact IDs without playing sound. Linux excludes the PipeWire aliases that follow the system default. On Windows use `target\release\rindra.exe`.

Copy a complete output ID from the list in place of `OUTPUT_ID`. The first command sends two seconds of silence. The second requests a 128-frame buffer and plays a quiet tone left then right. Start with your listening level low.

```sh
./target/release/rindra check 'OUTPUT_ID'
./target/release/rindra check 'OUTPUT_ID' --frames 128 --tone
```

The check uses the endpoint's default sample rate and channel count (2–64). It tests pair 1 by default. Use `--pair N` to test another pair. Omit `--frames` for the backend default. Compare requested frames with the observed callback sizes. Render time covers the signal generator only. The check stops on device loss and never tries a different output.

Run `cargo test --workspace --locked --all-features` for unit and engine tests without opening a device. On Debian, run `./scripts/check-pipewire.sh` after the release audio build to verify stereo playback and output loss on a private virtual sink. With both features, `./scripts/check-pipewire.sh --pairs` also records [two independent mixes and a device change](design/pipewire-baseline.md#independent-stereo-pairs). See the [test dependencies and measured Debian results](design/pipewire-baseline.md).

## Explore the design

Open the local HTML files in a browser. The previews use simulated inputs and sounds. They work without an audio interface, plugin installation or web server.

| Start here | Try this |
|---|---|
| [First setup](design/first-sound.html) | Choose an output, keyboard and instrument. Save and reopen a sample rack in the same tab. |
| [Rack, Mixer and Live](design/rindra.html) | Change scenes, adjust a level and explore the controls. |
| [Follow one note](design/signal-path.html#layers) | Press the pedal, release C4 and stop the strings. Watch the piano path. |
| [Physical faders](design/midi-learn.html#pickup) | Lower the physical fader to the recalled position before it takes control. |

## Development

**Continuing implementation?** Start with the [development handoff](HANDOFF.md) for the current milestone, next step and local checks.

1. Read the [first playable scope](design/first-playable.md) and [technology decisions](design/implementation-baseline.md).
2. Check the [development environment and release plan](design/build-and-release.md).
3. Compare the [engine tests and results](design/engine-tests.md) with the [reference sequence](design/note-trace.csv).

The [product design](design/conception.md) records the full sequence of decisions. The [Rust architecture](design/rust-architecture.md) describes the workspace and planned adapters.

## License

Rindra's original code and documentation are licensed under the [Apache License, Version 2.0](LICENSE). Third-party software, plugin names and sound libraries remain subject to their respective terms. The project distributes no commercial instruments, samples or activation data.
