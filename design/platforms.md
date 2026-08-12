# Rindra · Debian and Windows development proposal

[Product design](conception.md) · [Plugin hosting](plugin-hosting.md) · [Rehearsal tests](performance.md)

**Recommendation for review.** Target Windows 11 x64 from the first Rust milestone and keep Debian as the primary rehearsal system. Release each platform when its own live tests pass. The design stage has no Windows build or measured results.

## Windows support policy

The two available Windows systems both run Windows 11. Use one x64 build. Where practical, avoid an unnecessary Windows 11 dependency. Windows 10 22H2 remains unverified and outside the initial release criteria. [Rust's MSVC target](https://doc.rust-lang.org/stable/rustc/platform-support/windows-msvc.html) permits Windows 10, but the installed runtime, libraries, plugins and drivers have their own requirements. [Microsoft ended standard support for Windows 10 Home and Pro](https://learn.microsoft.com/en-us/lifecycle/products/windows-10-home-and-pro) on October 14, 2025.

| Environment | When | Evidence to collect |
|---|---|---|
| Debian workstation | Daily | Develop the shared engine, MIDI and mixer. Rehearse the Linux native and bridged paths. |
| Windows build runner | Each proposed change once CI is configured | Compile the Windows release and run automated tests with simulated devices. [GitHub's standard Windows images](https://github.com/actions/runner-images) run Windows Server. Track desktop validation separately. |
| Dedicated Windows 11 PC | Each playable milestone | Run the packaged build without development tools. Check startup, MIDI, output selection, plugin editors, preset recall and Flexible mode. This avoids rebooting the development machine for every test. |
| Dual-boot Windows 11 on the Debian laptop | Audio milestones and release candidates | Repeat the same rehearsal on the same hardware in both systems. Record driver, sample rate, buffer, dropouts, memory peak and measured latency. Use identical audio hardware and plugin presets where possible. |
| Optional Windows 10 22H2 x64 VM | If demand justifies investigation | Use an isolated, properly licensed VM and the same release artifact. Test installation, launch, loading a redistributable VST3, editor interaction, project save/reopen and uninstall. Record these as functional checks only. |

Before claiming live Windows 10 support, repeat the physical rehearsal on a real Windows 10 machine, potentially with a community tester. Include a real keyboard, pedal, device driver, sustained scene transitions and a full set. Keep the tested build and device details with results. Neither Windows 11 installation needs to be replaced or repartitioned.

## Optional local network testing

The dedicated Windows 11 PC and Debian laptop usually share a local network. The PC can be off for days without blocking development. Network access is only for transferring test builds and results. Rindra should run locally on either machine throughout a performance.

1. **While the PC is off**, run the Linux checks. Once Windows build automation exists, keep a Windows package and test fixtures for the same revision. Record any desktop checks as pending. No reboot or remote connection is needed.
2. **When both machines are available**, start a test session on demand. The proposed first workflow lets the Windows PC fetch the selected package from the laptop over the LAN. Unpack it in a separate test folder, leaving the last working build untouched. The same package can travel by USB if the network is unavailable.
3. **Run repeatable checks locally on Windows.** Test launch, project save and reload, simulated MIDI, Flexible mode and a redistributable test plugin. Keep commercial plugins, libraries and activation data on the machine where they are installed. Store results locally if the connection drops.
4. **Rehearse at the Windows keyboard.** Check editor focus and scaling, pedal release, audible glitches and responsiveness on physical outputs. Never start an audio test or replace a running build just because the PC rejoined the network.
5. **Compare results on Debian.** Match the build revision and test project before comparing results. Keep build status, automated checks and physical rehearsal separate. Record the OS build, audio device, driver, buffer, sample rate, plugin versions and any failures. Use the dual-boot laptop to repeat a discrepancy on identical hardware.

Start with package transfer and a local test launcher. Consider remote test execution later if manual launches become repetitive. No permanent network service is required for this proposal.

### Example of one test session

The names below are a proposal for the first playable milestone. There is no packaged Windows application, network share or Windows launcher yet.

| Step | Debian laptop | Dedicated Windows 11 PC |
|---|---|---|
| Prepare | Keep the Linux build and the Windows runner's `rindra-<revision>-win64.zip` for the same revision. Include a test project, short MIDI sequence, expected results and a [blank record](test-run.md). | Can remain off. |
| Transfer | Use a temporary shared folder on the local network or a USB drive. | Copy the selected ZIP to a local folder such as `RindraTests\<revision>`. Extract alongside previous versions. |
| Play | Run [A and B](technology-review.md#first-experiment-when-implementation-starts) with the built-in output. | Start the local executable manually. Check the selected output at a low level. Run the same tests using the Windows plugin installed locally. The laptop can disconnect. |
| Compare | Collect both records under the same revision. If the result differs, repeat on the dual-boot laptop. | Return `<revision>-win11-run.md` and any relevant timings using the same transfer method. Keep personal libraries and activation details local. |

The first successful session demonstrates that one revision can play a native instrument on both systems and restore its state after restart. Leave bridge testing and the full rehearsal as separate results.

## Why start early?

The available Pianoteq copy is for Windows, and Kontakt is a priority. A native Windows run can show whether a plugin, library and project work before adding Wine and yabridge to the comparison on Debian. This helps narrow down faults. Comparing two operating systems alone cannot isolate the bridge's latency.

[The Rust platform table](https://doc.rust-lang.org/rustc/platform-support.html) lists both x86_64-unknown-linux-gnu and x86_64-pc-windows-msvc as Tier 1 targets with host tools. Use one repository and one Rust workspace.

| Shared in Rust | Platform-specific work |
|---|---|
| MIDI routing, transpose, controller mappings and note releases | Device discovery, port identity and hot plugging |
| Instrument pool, Flexible mode, presets, mixer graph, effects and meters | Audio device opening, buffer negotiation and disconnect recovery |
| Interface layout, commands and project file format | Plugin editor parent windows, scaling, focus and keyboard input |
| VST3 lifecycle, class identity, state and processing tests | Module loading, paths, bridge detection and helper executables |

## First platform choices to evaluate

| Area | Debian | Windows x64 |
|---|---|---|
| Audio | Test the system PipeWire setup and available device backends | Test WASAPI with built-in audio, evaluate ASIO later with an interface |
| VST3 | Native Linux module or a separately bridged Windows plugin | Load the Windows VST3 directly |
| Plugin editor | Test X11 windows through XWayland on the reference laptop | Test Win32 editor creation, DPI changes and focus |
| Automated checks | Linux build and shared tests, plus a Debian rehearsal | Windows MSVC build and shared tests, plus a Windows rehearsal |

[CPAL's backend matrix](https://github.com/RustAudio/cpal) makes it a candidate for first audio tests. The [candidate Rust VST3 host](https://github.com/HelgeSverre/rust-vst3-host#platform-support) lists Win32 and X11 standalone editors. Its bundled 0.12.0 isolation helper rejects editor commands on both targets. [Test standalone windows inside Rindra workers](gui-comparison.md#the-plugin-editor-belongs-to-its-instrument) before relying on them for live recovery.

## First milestones

Use the [first playable scope and repeatable session](first-playable.md) to compare one revision on both systems. Follow the [shared Rust design](rust-architecture.md) for the simulated inputs and worker tests.

1. Run the same project and routing tests on Linux and Windows. Include C4 transposition, two independent keyboards, sustained scene switching and Flexible mode. A [Windows CI runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) can build and exercise deterministic tests when CI is configured. Keep commercial instruments and personal activation data out of CI.
2. Play a test tone and one instrument on each system. Open and close its editor during playback, save the project and restore it after restart. Use a freely distributable test fixture for automation and the musician's actual plugins in local rehearsals.
3. Confirm Pianoteq's actual plugin format. If VST3 is available, try the Windows build natively and the same version through the Linux bridge. Repeat with one real Kontakt library. Record the precise hardware and driver settings for each run.
4. Verify both stage setups independently with real keyboards, pedals and outputs before claiming live readiness. Schedule packaging, installers and release support separately.

## Moving projects

[Try opening a Debian show on Windows](project-recovery.html#transfer) · [Portable copies, local profiles and conflicting edits](project-storage.md#debian-to-windows-and-back)

Save the sound's format, class identity, vendor, version and state. Keep user-specific paths, bridge configuration and device assignments local. [Steinberg's VST3 bundle description](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BFormat.html) describes different binaries for each platform. Never infer compatibility from a matching filename alone.

On another system, locate the same sound, confirm any alternate implementation, restore state and check samples and activation. Keep unresolved entries intact and warn before playing with missing layers. Do not package vendor binaries, libraries or credentials in a Rindra project.
