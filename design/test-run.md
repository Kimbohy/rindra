# Rindra · Audio test record

[Debian output measurements](pipewire-baseline.md) · [First playable session](first-playable.md#first-session-to-repeat-on-both-computers) · [Experiment definitions](technology-review.md#first-experiment-when-implementation-starts) · [Rehearsal sequence](performance.md#rehearsal-sequence) · [Windows testing](platforms.md#optional-local-network-testing)

Copy one sheet per test configuration. Record unknown measurements as **unmeasured**. Reserve zero for an observed count. Keep test projects and results free of credentials, activation files and commercial sample data.

| Setup | Value |
|---|---|
| Run ID, date, build revision, test letter and repetition | |
| Status and reason | Pending |
| Machine, OS build, power profile and desktop session | |
| Audio backend, version, device, driver and assigned channels | |
| UI framework and version, renderer, viewport, scale, display refresh and meter rate | |
| Project format, storage adapter, base revision ID, export or recovery source | |
| Requested and observed sample rate and frames per callback, including range | |
| Host, mixer, direct or worker mode, Wine and yabridge versions if used | |
| Plugin format, version, preset, sample library and editor state | |
| MIDI sequence revision, keyboards, pedal, project and routing | |
| Pedal on entry per layer, shared pedal destinations and input backend | |
| Loaded, processing and retiring instruments at peak | |
| Layers intentionally unloaded, affected scenes and repeated load test | |
| Observed process sharing, worker buffer frames and plugin latency reports | |
| Effects per mix, sends, bypass state, sample-rate changes and limiter lookahead | |
| Warm-up, duration and change from comparison run | |

| Observation | Result |
|---|---|
| Key-to-sound method, sample count, median, 95th percentile and worst delay in ms | |
| Internal event-to-render timing in ms, if available | |
| Worst callback time, missed deadlines, device underruns and audible gaps | |
| Late or stale worker blocks, healthy layer continuity and timing alignment | |
| Peak CPU, host plus helper memory, sample loading and swapping | |
| Idle and active UI CPU, incremental RAM over engine-only baseline, GPU memory if available | |
| First useful frame, 95th percentile and worst frame times, input-to-visible response | |
| Two-finger capture and release, focus loss, Panic reachability and editor reopen memory | |
| Lost notes, stuck notes, extra attacks and pedal releases | |
| Peak MIDI queue use, late events, dropped attacks, unmatched releases and resets | |
| Keyboard removal detection time and effect on the remaining inputs | |
| Main and Monitor including return leakage and device fallback | |
| Added direct delay per mix, peak overshoot, stereo balance, tails and allocations after restart | |
| Editor, activation, state recall and any missing layers | |
| Save and draft times, peak disk usage, worker delays and missed deadlines during saves | |
| Recovered revision ID, state checksums, shared references and unresolved sounds preserved | |
| Transfer round trip, profile confirmation and monitor-only return after reopening | |
| Fault injected, affected instruments, healthy audio continuity and recovery | |
| Pass, fail or blocked, supporting file references and next check | |

Keep instrument attacks and hardware delay in the physical measurement. A rendered block duration alone cannot give key-to-sound latency. Mark physical output separation pending if only the two software mixes were checked.
