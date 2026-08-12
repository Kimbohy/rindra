# Step 12 · Choosing a Rust interface for Rindra

[Product design](conception.md) · [Rack, Mixer and Live](rindra.html) · [Try the compact mixer](gui-mixer.html) · [Audio architecture](audio-engine.md)

**Recommendation for review, 17 December 2026.** Prototype **Iced** first. Use **egui with eframe** for a direct comparison. Keep **Slint** in consideration if its declarative design tools appeal to the team and the touch test works. No native UI has been built or timed. CPU, RAM, GPU use, startup time and stability remain unranked.

The deciding task is moving piano and strings in opposite directions while a plugin editor is open. The faders must stay under the right fingers, the meters must remain legible, and MIDI and audio must continue even if the interface stalls. That is more useful for Rindra than comparing empty windows.

## Three candidates

| Question | Iced 0.14.0 | egui + eframe 0.38.1 | Slint 1.19.1 |
|---|---|---|---|
| How would we build the screens? | Rust views send typed messages. Rack selection, scene changes and mixer commands fit this model. | Draw the visible controls in Rust on each repaint. Good for experimenting with custom meters, curves and inspectors. | Define components in the Slint language and connect Rust models and callbacks. Good for a consistent visual system and quick layout edits. |
| How close can we get to the mockups? | Custom widgets and Canvas for faders, key zones and meter scales. Normal controls for lists and forms. | Precise drawing and hit testing with the painter. Budget time for consistent styling, navigation and stable widget IDs across scene changes. | Reusable components with property bindings, states and animations. Budget time for the additional UI language and model boundary. |
| What might cost CPU time? | Rebuilding a large view on every meter tick. Keep the static scale cached and update only visible meters. | Layout runs on every repaint. Limit the mixer to the visible bank and request timed repaints only when needed. | Changes to many bound properties can trigger unnecessary updates. Publish one snapshot for the visible channels. |
| What affects memory? | GPU surfaces, glyphs and cached geometry. Compare wgpu with the tiny-skia software renderer. | Font and texture atlases, retained interaction state, frame buffers and the graphics backend. Compare wgpu with glow. | Component models, image caches and renderer buffers. Compare winit with FemtoVG and software rendering. |
| Can two faders move independently? | Finger IDs available. Implement a mixer control that tracks each finger. | Raw touch IDs available. Keep each contact separate from mouse emulation. | The reviewed touch path converts a second contact into gesture handling. Verify an independent input path before relying on it. |
| Can it open a VST3 editor? | Send an open request to the worker. | Same worker route. The host also has an optional embedding feature with limits below. | Same worker route. |
| Maintenance and license | MIT. The project describes Iced as experimental. Isolate its API behind a small UI module. | MIT or Apache-2.0. Upstream warns about breaking changes. Keep egui and eframe versions aligned. | Upstream offers GPLv3, royalty-free and commercial options. Review the distribution choice before adoption. |

All three have desktop paths for Linux and Windows. A software renderer can help on machines with troublesome GPU drivers, but its CPU work competes with audio. Measure both paths under the same rehearsal load.

### Why I would start with Iced

Rindra already separates musical behavior from display state. Iced's messages give us a direct way to express actions such as **Select scene**, **Set monitor level** and **Show editor** in Rust. It offers the two rendering paths we want to compare on the Debian laptop, and we can preserve the custom look of the approved one-line wordmark, rack and mixer.

**When I would change the recommendation.** Move to egui if it delivers the same controls with better measured responsiveness or substantially less custom machinery. Choose Slint if its component workflow saves enough work, its distribution terms suit Rindra and independent faders pass the same test. A framework that interferes with audio during normal use fails regardless of how quickly it draws.

### Evidence for the comparison

- [Iced's project overview](https://github.com/iced-rs/iced) describes the programming model, renderers and project status. The [released feature set](https://docs.rs/crate/iced/0.14.0/features) includes X11 and Wayland. Its [winit adapter](https://github.com/iced-rs/iced/blob/38237dd294da3256c2ac4d3f8288fc73956c91e0/winit/src/conversion.rs#L599-L619) preserves finger IDs and cancellation. The [0.14.2 vertical slider](https://github.com/iced-rs/iced/blob/54abf81d13fec06d4d9ac754b03ce2c3313e8a1f/widget/src/vertical_slider.rs#L337-L373) uses a dragging flag and ignores the touch ID in those match arms. Test a custom control before assuming two stock sliders are independent.
- [egui's documentation](https://docs.rs/crate/egui/0.38.1) covers immediate layout. Its [repaint API](https://docs.rs/egui/latest/egui/struct.Context.html#method.request_repaint_after) allows idle windows to sleep. [eframe features](https://docs.rs/crate/eframe/0.38.1/features) include wgpu and glow. The [winit integration](https://github.com/emilk/egui/blob/4c9460b644b27168d16fdadf646f4390aab2250f/crates/egui-winit/src/lib.rs#L972-L1028) sends touch events and translates a primary contact into pointer events. Avoid applying the same movement twice. See the [upstream stability notes](https://github.com/emilk/egui).
- Slint documents [reactive bindings](https://github.com/slint-ui/slint/blob/5d235f5fbf237c74d18c1c6af4dd1821fe46acd0/internal/core/properties.rs#L1068-L1081), [renderer choices](https://docs.rs/slint/latest/slint/docs/cargo_features/index.html) and [distribution options](https://github.com/slint-ui/slint/blob/master/FAQ.md). Its [winit backend](https://github.com/slint-ui/slint/blob/5d235f5fbf237c74d18c1c6af4dd1821fe46acd0/internal/backends/winit/winitwindowadapter.rs#L1767-L1788) tracks contacts, but the [core recognizer](https://github.com/slint-ui/slint/blob/5d235f5fbf237c74d18c1c6af4dd1821fe46acd0/internal/core/input.rs#L2476-L2520) synthesizes a release when the second finger lands. Test a custom input adapter if needed. The project's open-source GPLv3 route and its separate desktop attribution option should be considered alongside [Rindra’s Apache-2.0 license](../LICENSE).

## The plugin editor belongs to its instrument

**Correction to the earlier hosting review.** The released `vst3-host` 0.12.0 helper cannot open isolated editors on our two targets. On Linux and Windows the [helper runs the command loop directly](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/bin/vst3-host-helper.rs#L43-L65), and its [GUI command handler returns an error](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/bin/vst3-host-helper.rs#L675-L690). An editor being listed by the scanner does not establish that it can open with that helper.

**Proposed solution.** Keep one Rindra worker process per independently protected instrument. Within that process load the VST3 directly and open a separate native window for the same instance. Start with the host's [standalone window code](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/window.rs#L151-L185). This requires a worker event loop and a working editor/audio threading strategy. We still need to prove that this works on both systems.

| Owner | What it does |
|---|---|
| Main Rindra window | Show **Open editor**, **Opening**, **Bring to front** or a useful error. Send a request with instrument ID and worker generation. Ignore late replies from a replaced worker. |
| Instrument worker | Create and service the plugin window on its UI thread. Verify native parent support and both directions of [VST3 resizing](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html). Closing the editor must leave the loaded sound and notes intact. |
| Audio and MIDI engine | Read prepared controls and publish meter snapshots. Never await focus, painting, window creation or a GUI response. Check the host's plugin lock during editor opening, especially on Windows. |

**Debian.** Start the main UI on Wayland. Try an X11 editor through XWayland in the worker, then test native X11 and a bridged Windows plugin separately. **Windows 11.** Use a Win32 worker window and test focus and DPI changes. If a worker cannot open its editor, report that limitation. Never silently move the instrument into the main process.

The optional [embedded editor](https://github.com/HelgeSverre/rust-vst3-host/blob/1f47ed1dcbaf38556b4d57719b99b0cf39704ec2/vst3-host/src/embed.rs#L1-L17) rejects native Wayland handles in this release. Its [optional egui dependency](https://docs.rs/crate/vst3-host/0.12.0) is on the 0.34 series, while this comparison uses 0.38.1. Check type compatibility and duplicate dependencies before sharing widgets. Embedding does not solve the isolated helper limitation. No framework gets extra credit for it here.

## A common mixer test

[Open the silent mixer](gui-mixer.html). Drag piano down and strings up, cross the two contacts and lift either finger. The other fader should still move. With a mouse, **Two-fader demo** illustrates the intended motion. **Paused**, **30 Hz** and **60 Hz** control the simulated meter display. **Panic** cancels movement and clears the bars. **Reset** restores the initial mix.

![Compact seven-strip monitor mixer with a dedicated return, master and Panic control](gui-mixer.png)

**Observed in the HTML studies.** In Chromium 159 at 1366 × 768 logical pixels the original Headphones view has seven faders, each 36 pixels wide, with fourteen meter bars. At 1024 × 600 its minimum page width is 1060, and Panic ends at x = 1036. The compact reference fits all seven strips at 1024 × 600 with 56-pixel fader areas, 44-pixel mute buttons and Panic fully visible. Below the compact width it scrolls the strips horizontally.

Browser checks covered opposing touch movements, crossing contacts, independent release, cancellation, focus loss, keyboard adjustments, mute, demo and Panic. They exercised synthetic input. The original desktop mockup is unchanged. Neither physical touch nor any Rust framework was exercised.

### How to compare the native candidates

1. **Prove the editor separately.** Use the same instrument worker from a small test controller. Open and close an editor 20 times during a sustained note. Check plugin text input, scaling at 100%, 125% and 150%, focus return and ongoing MIDI. Test native Linux first, native Windows 11 next and finally a bridged Windows instrument on Debian. A blocked editor must leave the other instruments and Rindra controls available.
2. **Reproduce the same workload.** Use a release build, identical font, mixer geometry, seven visible strips, fourteen meter bars and the same generated meter values. Keep 15 instruments in the model and draw only the visible bank. Separate the static layout from meter data. Keep the audio callback independent of redraw requests.
3. **Measure three runs per configuration.** On the same laptop, repeat each condition for 60 seconds after a warm-up. Compare idle, 30 Hz, 60 Hz, active dragging, scrolling and a minimized window. Repeat with the same five-sound project and an open editor. Record actual display rate, scale, renderer, power mode and build revision.
4. **Check correctness before ranking speed.** Reject lost drags, incorrect scene changes, duplicate events, unavailable Panic or new audio dropouts. Pause rendering deliberately in the prototype and confirm the keyboard and pedal still work. Repeat on a physical touchscreen when available.
5. **Compare within each OS.** Subtract the same engine-only baseline from the combined run. Record UI and worker memory separately and note shared pages. Compare steady and peak CPU, process memory, GPU memory where available, time to first useful frame, 95th-percentile and worst frame times, and input-to-visible response. Check for retained memory after repeated editor opens. Use the [run sheet](test-run.md).

A 30 Hz meter update has 33.3 ms between display updates. At 60 Hz that interval is 16.7 ms. Faders should respond to input immediately even with meters paused. These are display intervals. The audio engine still follows device deadlines. Start with 30 Hz meters, stop invisible updates and promote to 60 Hz only if the rehearsal stays clean and the difference is useful.

### Decision record

| Native result | Iced | egui | Slint |
|---|---|---|---|
| Reliable two-fader control and accessible Panic | Pending | Pending | Pending |
| Editor interaction during sustained playback | Pending | Pending | Pending |
| Idle and active CPU, incremental RAM and GPU memory | Unmeasured | Unmeasured | Unmeasured |
| Frame timing, input response and missed audio deadlines | Unmeasured | Unmeasured | Unmeasured |

The chosen framework should own only presentation and interaction. Project files, instrument workers, MIDI routing and audio scheduling should have no dependency on its widget types.
