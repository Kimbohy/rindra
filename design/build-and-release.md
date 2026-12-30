# Step 20 · Development, testing and distribution

[Technology decisions](implementation-baseline.md) · [First engine tests](engine-tests.md) · [Windows workflow](platforms.md) · [Run sheet](test-run.md)

**Implementation update · 21 December 2026.** The workspace, [engine tests](engine-tests.md), [PipeWire and MIDI checks](pipewire-baseline.md) and [first native VST3 tests](vst3-baseline.md) are complete. The environment observations below describe the earlier preflight. [Live playback](live-vst3.md) has run on Debian with virtual devices. Windows execution, CI and release are pending.

## What is available

| Check | Observation | Consequence |
|---|---|---|
| Reference laptop | Debian 13 x86-64, Ryzen 5 PRO 5650U, 6 cores and 12 threads. The OS reports about 11 GiB usable RAM. | Use built-in stereo first. Measure the host, worker and sample memory together before setting a practical instrument count. |
| Rust | Rust 1.100.1, Cargo 1.100.1, rustfmt, Clippy, Linux target and build-essential installed. | Enough for standard-library engine tests. Use Rust 2024 and the same toolchain for comparison builds. The minimum supported Rust version remains untested. |
| Debian audio | PipeWire 1.4.2. Read-only settings reported 48 kHz, quantum 1,024 and no forced quantum. | One such period would take 21.33 ms. Actual stream size and physical latency are unknown. Leave system-wide settings alone. |
| Native dependencies | X11 and XCB headers present. Missing pkg-config provider, ALSA, PipeWire, SPA, Wayland and xkbcommon development packages, Clang and libclang. | Add only when starting the corresponding native adapter. No need for these in the core milestone. |
| Plugins | Zam effects found. Wine, yabridgectl and Carla absent from the command path. No playable instrument validated. | Obtain the same native test instrument release on each machine for the first sound test. Reserve bridge work for a separate environment. |
| Windows | The dedicated Windows 11 PC and the dual-boot installation are planned test systems. Both remain unchecked. | Carry on locally. Keep the Windows column pending until it runs there. |

## Workspace transition at implementation

Rindra has its own local Git repository inside a larger working tree. Run Git commands from the Rindra root and follow the [commit workflow](../AGENTS.md). Keep private racks, plugin data and local results under `.rindra-local/`, outside public fixtures.

1. Keep the existing root package `rindra`. Make the root manifest a workspace with [resolver 3](https://doc.rust-lang.org/edition-guide/rust-2024/cargo-resolver.html) and shared edition and license fields. Add `crates/rindra-core` first. The `crates/rindra-protocol` and `crates/rindra-worker` packages are now part of the workspace. Use one workspace [lockfile](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html).
2. The unused [VST 2.4 scaffold dependency](https://docs.rs/crate/vst/0.4.0) was removed during the first Rust change. The lockfile includes CPAL for the optional audio feature. Keep the core free of third-party dependencies. No native library is needed for its tests.
3. Keep the root executable separate from the worker. Version their protocol together. Keep all packages private to the workspace with `publish = false` until there is an intentional registry release. Apply the [workspace ownership rules](rust-architecture.md#start-with-a-small-workspace).
4. Build the player and worker alone with `cargo build --locked --release -p rindra -p rindra-worker --all-features`. The full workspace build also includes [`rindra-mcp`](../crates/rindra-mcp/Cargo.toml), an optional Linux companion. Its [Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk) and Tokio dependencies stay in the companion. Run `./scripts/check-pipewire.sh --play` without sharing and `./scripts/check-pipewire.sh --mcp` with sharing. Review the companion's additional dependencies and licenses before distributing it.

## Native setup when needed

**Debian.** The following read-only APT simulation succeeded against the local package lists. It proposed 20 new packages, zero upgrades and zero removals. Repeat before a future install because package availability changes. [CPAL](https://github.com/RustAudio/cpal/blob/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/README.md) documents its audio prerequisites. The released SPA build script uses bindgen, which [requires libclang](https://rust-lang.github.io/rust-bindgen/requirements.html).

```sh
apt-get --simulate --no-install-recommends install \
  pkgconf libasound2-dev libpipewire-0.3-dev libspa-0.2-dev libclang-dev clang \
  libxcb1-dev libx11-dev libxkbcommon-dev libwayland-dev
```

Check the actual build in a clean Debian environment. Verify the main window on Wayland and the plugin editor through XWayland in a graphical session. Retain an X11 test. Rerun with another Linux distribution before claiming support there.

**Windows 11 x64.** Build with `x86_64-pc-windows-msvc`, matching Rust, the Visual C++ build tools and Windows SDK. Follow the [Rust MSVC prerequisites](https://rust-lang.github.io/rustup/installation/windows-msvc.html). Run shared tests on the builder, then test a local copy of the packaged application on the dedicated PC without development tools. Repeat differences on dual boot. The [local network transfer](platforms.md#optional-local-network-testing) is optional. No network service is needed to play.

## Checks for each revision

Run these checks from the project root on Linux and Windows with the native prerequisites installed.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --all-features --locked
```

Use `cargo test --locked -p rindra-core` for the dependency-free engine alone. On Debian, run [the private PipeWire test](pipewire-baseline.md#isolated-routing-and-device-loss) after the audio build. Include [the virtual keyboard performance](pipewire-baseline.md#midi-to-audio-on-two-virtual-keyboards) when both native features are enabled. Later add an offline render comparison, deliberate worker stall and exit, and corrupted project recovery. Keep commercial plugins and activation data out of CI. A future [CI workflow](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) should report Linux and Windows independently. Run physical checks manually, even when automated checks pass.

| Evidence | Pass condition | Today |
|---|---|---|
| Shared engine | All [reference cases](engine-tests.md) pass on one revision on both targets. | Debian passed. Windows core compiled, execution pending. |
| First sound | Real key, pedal, standalone editor, saved state and restart pass on each system. | Pending |
| Isolation | Healthy worker output matches a clean reference through the injected failure. Recovery waits for permission and new notes. | Pending |
| Stage use | [Rehearsal sequence](performance.md#rehearsal-sequence) passes, including real output separation and no unwanted fallback. | Pending |

Run normal cases three times after warm-up. Require zero missed deadlines, audible interruptions, stuck notes and wrong routes. Record deliberate faults separately. Aim for physical key-to-sound delay below 10 ms on a suitable setup. Report method, median, 95th percentile and worst delay. Report internal timing separately.

## License and packaging

Use [Apache-2.0](../LICENSE) for Rindra's original code and documentation. This [open-source license](https://opensource.org/license/apache-2-0) allows reuse and includes an express patent grant under its terms. It permits closed modifications. Both packages inherit the [Cargo license field](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields) from the workspace.

- Retain the license and applicable notices, identify modified third-party files and review any upstream NOTICE requirements under [section 4](https://www.apache.org/licenses/LICENSE-2.0). The [candidate inventory](dependency-review.csv) records declared license expressions. For example, select Apache-2.0 for self_cell where offered. Preserve both sets of obligations for an AND expression such as dpi. Check bundled SQLite, assets and native dependencies separately. [SQLite describes its own terms](https://www.sqlite.org/copyright.html).
- Generate third-party notices from the actual release lockfile and distributed contents. Check each included library and asset. Do not assume the candidate inventory clears a binary for distribution. Respect [Steinberg's SDK and trademark guidance](https://steinbergmedia.github.io/vst3_dev_portal/pages/VST%2B3%2BLicensing/Index.html). Keep the original rindra wordmark.
- For local tests first produce a Debian archive and Windows ZIP with matching executable and worker, licenses, notices, revision, checksums, sample project and expected test results. Verify clean extraction and startup from a path containing spaces. Keep the previous version available. Test a native Debian package later.
- Leave plugins, bridge installations, sample libraries, authorizations and personal rack files on the musician's machine. Inspect logs and project state for personal information before sharing. Publish each platform only after its own tests. Windows 10, macOS and other plugin formats have no compatibility claim.
