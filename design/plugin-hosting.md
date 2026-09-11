# Step 07 · Plugin hosting on Debian

[Product design](conception.md) · [Live scene changes](scene-change.html) · [Audio routing](audio-routing.md)

**Starting approach.** Use the [shared VST3 worker adapter](implementation-baseline.md) for Debian and Windows 11. Check a native Linux effect and a bridged Windows instrument early. The current plugin scope covers Linux and Windows builds only. Rindra owns the instrument pool, MIDI routing, live transitions and mixer. Keep the adapter replaceable. The [first native checks](vst3-baseline.md) cover discovery, offline rendering and scan failures. The [live test](live-vst3.md) covers three isolated native instances on Debian.

## Try the session check

[Open the plugin manager study](plugin-manager.html). It is also linked from **Add instrument** in the Rack preview. The examples are independent of the real machine and of the other previews.

1. Start with **Soft Pad** active. Select **Grand Piano**. Its only layer is still unprepared, so this preview keeps Soft Pad. Run the simulated checks, confirm the audition and select **Switch to Grand Piano**.
2. Select **Piano & Strings**. The scene changes immediately. Concert Grand and Warm Pad play while the missing Studio Strings library triggers a warning. Electric Bass uses a different Kontakt patch and remains available.
3. Choose **Library located**, rerun checks and confirm the audition. The recovered strings remain silent until you choose **Apply ready layers** or select the scene again. Try a failed audition as well.
4. Change **Pianoteq example** to review a different setup. Each selection restarts the story. The example buttons represent outcomes after the musician resolves an issue. They never install, authorize or modify software.

![Piano and pad active with strings skipped in Flexible mode](plugin-manager.png)

### Starting defaults

- Start with VST3. Evaluate CLAP and LV2 later. Identify the available Windows plugin formats before committing to any legacy support.
- Provide a guided check for Windows plugins. Show the affected file, environment and next action in advanced details. Keep setup changes out of a performance.
- Separate discovery from live execution. Test scanning in a disposable process first. Use one worker per independent instance. Keep direct execution as a controlled comparison. Never change protection automatically during a performance.
- Readiness is specific to a saved sound and the current setup. Invalidate previous results when plugin identity, saved state, sample location, bridge configuration or relevant device settings change. Recheck affected sounds without interrupting a live scene. When the host cannot determine a problem automatically, request an audition.

[Next study — measuring latency and containing failures](performance.md)

## What the musician should see

1. **Add instrument** lists available sounds together, with a small Native or Windows badge. Show location, version, format and bridge details on demand. Keep native and bridged copies distinct when restoring a project.
2. Opening a sound prepares it away from the live audio callback. Open its editor in a separate window first. Let the musician close the editor while continuing to play.
3. A project check distinguishes **Found**, **Needs attention** and **Ready for this session**. A scan alone cannot establish readiness. Check the expected plugin, restored state, sample availability where detectable, and processing. Offer a manual audition where a plugin cannot report missing content or activation reliably.
4. Before a live preset change, prepare the new sound separately if the old sound must ring out. In Flexible mode, activate all prepared layers together and identify any skipped sounds. The preview keeps the previous scene only when no target layer can play. Never silently swap a plugin or patch.

## Two Debian checks to run early

The reference laptop runs Debian 13 in a Wayland session. XWayland is installed. The local package candidate for wine64 is 10.0~repack-6, with wine64 uninstalled and neither wine nor yabridgectl found on PATH. The local VST3 directory contains Zam plugins including ZamEQ2 and ZamVerb. These observations are from file and package inspection only.

- **Editors.** The [HelgeSverre Rust host platform table](https://github.com/HelgeSverre/rust-vst3-host#platform-support) documents X11 editors on Linux and a limitation with native Wayland handles. Test an X11 editor window via XWayland on this desktop. Check scaling, typing, dragging controls, focus, close and reopen during playback. Keep the worker independent of the main Iced window.
- **Windows bridge.** [Debian 13 packages Wine 10](https://packages.debian.org/trixie/wine64). The [yabridge compatibility notes](https://github.com/robbert-vdh/yabridge#common-issues) flag Wine 10.x with yabridge 5.1.1. Do not assume this particular combination works. At prototype time verify a compatible pair in a separate test environment and record the versions. Leave existing Wine setups and plugin licenses under the musician's control.

## Instrument priorities

| Instrument | Evidence | First question for rehearsal |
|---|---|---|
| Pianoteq for Windows | Only the Windows copy is available. The exact version, plugin format and activation status are unconfirmed. | Confirm the build and plugin format first. If it includes VST3, test activation, editor interaction, sustain and preset recall via Wine and yabridge. A standalone executable alone cannot serve as a VST3 plugin. |
| Kontakt | [Kontakt 8 specifications](https://www.native-instruments.com/products/kontakt) list Windows VST3 and installation via Native Access. [yabridge](https://github.com/robbert-vdh/yabridge) notes extra work for Native Access. | Identify the actual Kontakt version. Verify activation, a real library and editor in the bridge environment before diagnosing Rindra. Then test two prepared patches with overlapping tails and measure peak memory. |
| Hammond B-3X | [IK Multimedia](https://ikmultimedia.com/products/hammondb3x?pkey=hammondb3x) lists Windows VST3. | If this is the installed organ, check authorization, drawbars, rotary speed control and project recall. |
| Waterfall B3 | [Universal Audio's catalog](https://help.uaudio.com/hc/en-us/articles/5230697410836-Which-UAD-Plug-Ins-Are-Available-Natively-and-in-UAD-Spark-Studio) lists the organ. [UAD Native requirements](https://help.uaudio.com/hc/en-us/articles/5172379808276-UAD-Native-Plug-ins-UADx-and-UAD-Spark-Studio-System-Requirements) specify UA Connect and an iLok account. | Verify installation and authorized playback under the intended setup first. Linux operation is unconfirmed. |

For the proposed [native Windows build](platforms.md), test with the Windows VST3 directly. For a Windows plugin running on Linux, verify the same version and bridge in a reference host first. A failure there points to investigating the bridge, plugin or environment before changing Rindra. A pass there still requires an independent Rindra test.

## Reusable components to compare

| Candidate | Why evaluate it | What remains open |
|---|---|---|
| [HelgeSverre rust-vst3-host](https://github.com/HelgeSverre/rust-vst3-host) | [Crate documentation](https://docs.rs/crate/vst3-host/latest) describes child-process scanning, state, MIDI, custom audio processing and optional isolation. First prototype candidate. | The bundled helper in 0.12.0 rejects editor commands on Debian and Windows. [Test a standalone editor inside a Rindra worker](gui-comparison.md#the-plugin-editor-belongs-to-its-instrument). Verify callback timing, controller mapping and multiple outputs independently. |
| [Coupler vst3-rs](https://github.com/coupler-rs/vst3-rs) and [Steinberg VST3 SDK](https://github.com/steinbergmedia/vst3sdk) | Lower-level Rust bindings and the official SDK as a fallback if the higher-level host falls short. The SDK repository lists MIT terms. | More lifecycle, threading, editor and unsafe interface code for Rindra to maintain. Review the actual dependency versions and licenses before distribution. |
| [Carla](https://github.com/falkTX/Carla) | Existing multi-format host with rack and patchbay features. Useful as an independent comparison for native and bridged VST3. | Assess integration boundaries and licensing before considering reuse inside Rindra. |
| [Wine and yabridge](https://github.com/robbert-vdh/yabridge) | A Windows VST3 can appear as a Linux VST3 through the bridge. Keep this optional so a native setup has no Wine dependency. | Does not turn VST2 into VST3. Test each installed version, activation method, sample path and desktop. |
| [Clack](https://github.com/prokopyl/clack) | Candidate for a later CLAP host adapter. | Plan CLAP and LV2 independently of the first VST3 evaluation. |

The initial [deprecated VST 2.4 dependency](https://docs.rs/crate/vst/0.4.0) was removed during the [workspace transition](build-and-release.md#workspace-transition-at-implementation). Rindra uses [Apache-2.0](../LICENSE).

## Reliability and evidence

- Scan a plugin in a disposable process, cache the result and allow an explicit rescan after failures. Scanning, live crash containment and deadline handling are three distinct concerns.
- [yabridge's plugin groups documentation](https://github.com/robbert-vdh/yabridge#plugin-groups) describes shared hosting of instances of the same VST3 plugin. Two Kontakt patches may share a failure even when separately preloaded. Test this with disposable projects. Do not promise one independent process per instrument.
- Compare native playback, a bridged plugin in the reference host, then that same bridged plugin in Rindra. Record the instrument, preset, version, host, display session, bridge, sample rate, buffer, memory peak, missed deadlines and measured key-to-sound latency. Different instruments cannot by themselves establish bridge overhead.
- Start with a local Zam effect for scan, editor and state checks. Then test the Windows builds of Pianoteq and Kontakt, followed by the actual B3 product. Reopen the project after a full restart. Test rapid scene changes, repeated notes, sustain release, live controller moves and a missing sample library. Include a full rehearsal with 5–15 instruments and all required mixes.
- Test stalled processing using a controlled test plugin. Check that the chosen design can keep other instruments playing without an unbounded wait. Record added buffering and keep the other sounds aligned during a fault.
