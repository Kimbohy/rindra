# Step 06 · Audio routing and monitoring

[Product design](conception.md) · [Interactive routing study](audio-routing.html) · [Mixer view](mixer.png)

## Offline mixer in rindra-core

The [mixer](../crates/rindra-core/src/mixer.rs) splits each accepted stereo worker block before applying any send level. A new engine sends each instrument to Main and Monitor at unity until the caller prepares a custom layout.

For a custom layout, start with [`MixPlan::default()`](../crates/rindra-core/src/mixer/plan.rs). This draft contains Main and Monitor with no connections. Add the desired groups, outputs, monitors and sends explicitly. Prepare it with `Engine::prepare_mixer` before the first interval. Preparation validates the endpoints, rejects duplicate sends and cycles, orders nested groups and reserves one stereo buffer per group for the chosen maximum frame count. A failed draft leaves the previous mixer intact.

- A group applies its master to the sum before sending it onward. Public outputs and monitors are final destinations. A console return can go directly to one or more monitors only. Even a send starting at zero gain must obey these rules.
- Send and master levels use linear amplitude from 0 to 1. Startup settings apply immediately. Later gain and mute changes ramp over one interval, including when a worker is late or a mix has no output. Moving a muted fader sets its next audible level.
- Call `Engine::process`, then `mix_outputs` once per interval with worker results in stable rack order. Provide the console separately. A missing worker contributes silence across all mixes. Panic invalidates instrument audio while leaving the private input available.
- A `BusOutput` binds a logical mix to a caller-owned stereo buffer for the interval. An unassigned buffer is cleared. Omitting a bus keeps its controls available. Output bindings belong to the caller and never change the graph. Group handles and mismatched bus roles are rejected.

Run `cargo test --locked -p rindra-core` for the [tested example](../crates/rindra-core/src/mixer/plan.rs), [strip and master tests](../crates/rindra-core/tests/mixer.rs) and [routing tests](../crates/rindra-core/tests/buses.rs). These use in-memory signals. The [PipeWire tests](pipewire-baseline.md#independent-stereo-pairs) use virtual devices. Physical routing still needs separate checks.

## Live mixer in the CLI

The [player](../src/audio/play/mod.rs) prepares a plan from the [rack](project-storage.md#implemented-rack-snapshots) and [startup options](../README.md#mix-instruments-and-monitors). New instruments have independent Main and Monitor sends at the same initial level. A custom send starts at the level given for that route. Each launch defaults to `main` on pair 1. Unassigned mixes stay editable.

The [controller](../src/audio/play/mix/controls.rs) resolves names and converts dB to linear gain outside the audio callback. It queues up to 32 fixed-size edits and updates the in-memory rack only when the queue accepts an edit. At each block boundary the callback applies the edits waiting at that point. Routing changes require a new launch.

### Live meters

The [`meters` command](../README.md#find-a-silent-signal) reports a snapshot during playback. [MIDI activity](../src/midi/activity.rs) uses one atomic word per input for the last valid note or CC 0–119 and its arrival time in milliseconds. Activity expires after one second. It includes messages consumed by Learn and notes outside a layer’s ranges. A disconnected input takes precedence over the previous message.

For each successful block the [player](../src/audio/play/meters.rs) takes the maximum absolute value separately for left and right. It reads only the active frames of each online instrument’s original stereo buffer and each assigned mix after its master. The control thread applies the same ±0.25 ceiling as the device adapter to the output peak before converting it to dBFS. A higher original peak adds a warning. This measures the samples before conversion to the hardware format.

The audio callback publishes a fixed-size reading through a separate 64-slot queue. The control thread keeps up to 1,024 blocks from the last 200 ms by callback time. Panic and changes to the set of online instruments clear the peak history. A muted output shows only its latest block, including the one-block fade. On unmute the new peak window starts with the first unmuted block. If the queue fills, the renderer skips metering until the reader discards the backlog. The CLI reports a missing reading until a fresh block arrives. Meter history stays out of rack files.

[Player tests](../src/audio/play/tests/meters.rs) cover variable block sizes, stale readings, disconnect, sustain, mute, Panic, stereo peaks and the output ceiling. [Private PipeWire recordings](pipewire-baseline.md#live-meter-readings) compare displayed peaks with recorded samples.

### Multiple pairs on one device

[Local assignments](../README.md#assign-stereo-output-pairs) bind distinct outputs and monitors to non-overlapping pairs on one device. The player checks the pairs against the reported channel count before opening keyboards or loading instruments. One explicit assignment replaces the default. Neither the device nor the pair numbers travel with the rack.

The [native stream](../src/audio/stream.rs) uses the endpoint's default channel count, from 2 to 64. The upper bound follows PipeWire's `SPA_AUDIO_MAX_CHANNELS` and limits only simultaneous device channels. The player preallocates a stereo buffer per assignment. Once per interval, it passes the active portions of all buffers to `mix_outputs` together. Each worker block is consumed once. Each mix is clamped independently to ±0.25 and written to the selected channels. All other channels are cleared on every callback.

Output loss stops the stream. Reassign explicitly at the next launch. The [four-channel test](pipewire-baseline.md#independent-stereo-pairs) exercises both mixes and verifies the new mapping after removing a virtual device. Independently clocked devices still require drift and latency tests.

### Live console return

The [console input](../README.md#monitor-the-console-return) is optional. The [player](../src/audio/play/capture.rs) opens it only when this launch names one input and the routing includes a direct send to an assigned monitor. Saved sends alone leave capture off. A mute keeps the stream open and draining. Panic clears instrument voices independently of the return.

- `audio-inputs` lists named input-only endpoints. This excludes synthetic defaults and output devices that expose loopback as duplex. PipeWire may also list virtual sources and recording clients. Confirm the actual console ID. An ambiguous or missing ID leaves the return offline.
- Use the device's default channel count (1–64) and sample rate. The rate must match playback. Capture accepts f32, i16, i24 and i32. A stereo pair uses consecutive channels, starting at 1, 3 and so on. Mono is duplicated when the pair option is omitted. A frame with either sample nonfinite becomes silence.
- Each attempt owns a [bounded ring](../src/audio/play/capture/queue.rs) of 32,768 stereo frames. The input publishes whole blocks up to 8,192 frames. The return starts once the queue holds the requested block plus a reserve equal to the larger of the last input and current output block sizes. The callbacks never wait for one another. The player supplies the return separately to `mix_outputs`, even when several monitors receive it.
- On underflow, overflow or a reported input xrun the reader discards queued frames, supplies silence and rebuilds the reserve. If the queue exceeds the current request plus twice the reserve, the reader drops the oldest frames to keep one reserve. `mix` reports these resets and input xruns for the current attempt. This bounds delay but cannot correct clock drift. Independent clocks can cause audible gaps or skips.
- The control thread watches for input errors and stopped callbacks. It allows six seconds for the first block, then the longer of half a second or three input periods. A failed stream stays offline. Instruments continue while a background thread handles `retry return` for the original ID. The output switches to a fresh queue at a block boundary. The control thread reclaims the old queue.

The [recorded isolation test](pipewire-baseline.md#monitor-only-console-return) covers mute, Panic, a missing source, a spare source and a replacement. Physical return latency and long runs on separate clocks are still unmeasured.

## Use the same project at home and on stage

Rindra should work with the laptop alone. A musician who later adds an audio interface should be able to assign the existing mixes to new outputs once for the whole project. The setups below are examples, not detected hardware.

| Setup | Main | Monitor |
|---|---|---|
| Laptop with one stereo pair | Built-in playback | Keep its settings. To hear it, release the pair from Main and assign it to Monitor. |
| Interface with two independent stereo pairs | USB outputs 1–2 | USB outputs 3–4 feeding headphones or a monitor system |
| Interface and laptop | USB outputs 1–2 | Built-in stereo feeding headphones |

A headphone socket that mirrors Main carries the same mix. List destinations by independently routable channels. In the proposed simple view, a physical pair can belong to only one mix at a time. With only one pair, Rindra should never combine a private mix with Main automatically.

![An example with interface outputs for the audience and laptop headphones for the musician](audio-routing.png)

## Proposed workflow

1. Choose a hardware profile. For a first session, offer the current playback destination as Main. Leave unavailable destinations unassigned.
2. In the mixer, adjust each source independently for Main and Monitor. A send is the amount of one source that goes to a mix. Start Monitor sends before the Main fader, so adjusting the audience mix leaves the musician's balance intact.
3. Add hardware inputs only when requested. Start their sends off. A microphone or guitar can go to Main, Monitor, both or neither. Keep the console return on a dedicated monitor-only path with no route back to Main, even through future effects.
4. Show an output summary before Live mode. Name missing inputs and outputs. When hardware disappears, preserve the assignment, silence the affected path and request an explicit restore. Avoid unexpected playback through another device.
5. Keep scenes independent of port numbers. Proposed hardware profiles remember devices, input channels and output assignments. Projects retain named instruments, input tracks, buses, sends and levels. A profile change should never require editing each song.

The **Laptop only** study includes a single stereo pair and deliberately leaves out external capture. The USB examples assume four inputs and four outputs. Try **Both devices**, enable Guitar for Main and Console return for Monitor, then choose **Disconnect USB**. Only the laptop monitor path for the virtual instruments should remain. The controls simulate routing in memory. They do not detect devices, switch real ports or save settings.

## Agreed mixer features

- **No fixed bus count.** A musician may create custom buses and monitor mixes up to the resources available. A group feeding Main consumes processing resources but needs no extra hardware output. A separate stereo feed to a drummer needs two independently addressable channels. Keep unassigned mixes editable for rehearsal.
- **Built-in processing.** Include EQ, compressor, limiter and reverb. Allow third-party effect plugins too. Proposed defaults are bypassed effects and independent settings per mix. [Compare Main and headphone effects](mixer-effects.html) and review the [proposed signal path](mixer-effects.md#what-reaches-each-output). Show the delay before enabling a processor.
- **Two levels of setup.** Automatically use available system settings on first launch. Expose manual driver, device, sample rate, buffer and channel selection in Advanced. Show the actual settings if a device or audio server cannot honor the request. Avoid unexpected restarts on stage.

### Try a second monitor mix

Open [Advanced setup](audio-routing.html#advanced) and select **Both devices**. Add a **Monitor mix** named Drummer. Assign USB 3–4, then enable Concert Grand and Console return for that mix. Main stays on USB 1–2 and the original Monitor keeps the laptop output. Use **Mix beside Main** to switch between them. An **Output bus** can feed an external destination but cannot receive the console return.

![A third stereo feed for the drummer](audio-advanced.png)

The study models independent stereo outputs and effect selection. It does not implement internal subgroup routing, mono buses, DSP, driver negotiation or hardware detection. Refreshing the page resets the example.

## Proposed extension points

- Begin with Main and Monitor. Use the same bus model for an optional second monitor mix or an instrument group sent separately to the engineer. Allow mono channels and stereo pairs where the device provides them.
- Represent a hardware input and an instrument as different sources feeding the same mixer controls. Reserve space for optional insert effects on microphone, guitar, instrument and group channels.
- When a device already monitors an input directly, offer per-input software monitoring so the musician can avoid hearing the input twice.

## Audio engine questions for the prototype

- Start with the system audio configuration and display the actual sample rate and buffer. Where supported, test 48 kHz at 128 samples, then compare 64 and 256. Measure MIDI-to-audio latency, input monitoring delay and dropouts separately. These are experiments, not targets already achieved.
- Use one device with independent outputs as a baseline. Test separate devices for drift, extra buffering and relative delay over a full rehearsal. If the backend cannot synchronize them reliably, flag the setup before Live mode and preserve the single-device option.
- Verify that an output change, a scene change and a device disconnect never send the private return to Main. Test the real audio graph, including reconnect behavior, before claiming isolation.
- Rehearse a 5–15 instrument project while monitoring an input. Check the most demanding scene transition with both the incoming and outgoing sounds active.
