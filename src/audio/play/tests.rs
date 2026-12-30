mod buttons;
mod faders;
#[cfg(target_os = "linux")]
mod inspection;
mod learn;
mod meters;
mod scenes;

use super::*;
use rindra_core::Message;
use std::time::Duration;

fn setup() -> (Player, midi::Writer, midi::Writer) {
    let (a, first) = midi::pipe();
    let (b, second) = midi::pipe();
    let routing = mix::Mix::stereo([0.0, 0.0]).resolve(2, &[]).unwrap();
    let player = Player::new(
        48000,
        vec![first, second],
        Arc::default(),
        routing.bind(2).unwrap(),
    )
    .unwrap();
    (player, a, b)
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s.abs()).fold(0.0, f32::max)
}

#[test]
fn arrival_times_merge_stably_and_future_notes_wait() {
    let (mut player, mut a, mut b) = setup();
    let now = Instant::now();
    let tie = now - Duration::from_millis(1);
    b.capture(now - Duration::from_millis(4), &[0x90, 52, 90]);
    a.capture(tie, &[0x90, 53, 90]);
    a.capture(tie, &[0x90, 54, 90]);
    b.capture(tie, &[0x90, 55, 90]);
    b.capture(now + Duration::from_millis(1), &[0x90, 56, 90]);
    player.block(now, 128).unwrap();
    let ordered: Vec<_> = player
        .events
        .iter()
        .map(|e| match e.command {
            Command::Midi {
                message: Message::NoteOn { key, .. },
                ..
            } => (e.sample, key),
            _ => panic!("expected note"),
        })
        .collect();
    assert_eq!(ordered, [(0, 52), (79, 53), (79, 54), (79, 55)]);
    player.block(now + Duration::from_millis(2), 64).unwrap();
    assert_eq!(player.events.len(), 1);
    assert_eq!(player.events[0].sample, 128 + 15);
}

#[test]
fn same_note_pedal_and_removal_are_independent_per_keyboard() {
    let (mut player, mut a, mut b) = setup();
    let now = Instant::now();
    let at = now - Duration::from_secs(1);
    let mut out = [0.0; 4096];
    a.capture(at, &[0x90, 69, 127]);
    a.capture(at, &[0xb0, 64, 127]);
    a.capture(at, &[0x80, 69, 0]);
    b.capture(at, &[0x90, 69, 127]);
    player.render(&mut out, now);
    assert!((peak(&out) - 0.05).abs() < 0.0001);
    player.keyboards[0].reader.stop();
    player.render(&mut out, now);
    assert!((peak(&out) - 0.025).abs() < 0.0001);
    b.capture(at, &[0x90, 69, 0]);
    player.render(&mut out, now);
    assert_eq!(peak(&out[3600..]), 0.0);
    assert_eq!(player.engine.held_presses(), 0);
}

#[test]
fn sustain_is_channel_local_and_lift_preserves_a_held_repeat() {
    let (mut player, mut a, _) = setup();
    let now = Instant::now();
    let at = now - Duration::from_secs(1);
    let mut out = [0.0; 4096];
    for bytes in [
        [0x90, 69, 127],
        [0xb0, 64, 64],
        [0x90, 69, 0],
        [0x91, 69, 127],
    ] {
        a.capture(at, &bytes);
    }
    player.render(&mut out, now);
    a.capture(at, &[0x81, 69, 0]);
    player.render(&mut out, now);
    assert!((peak(&out[3600..]) - 0.025).abs() < 0.0001);
    a.capture(at, &[0x90, 69, 127]);
    a.capture(at, &[0xb0, 64, 63]);
    player.render(&mut out, now);
    assert!((peak(&out[3600..]) - 0.025).abs() < 0.0001);
    a.capture(at, &[0x80, 69, 0]);
    player.render(&mut out, now);
    assert_eq!(peak(&out[3600..]), 0.0);
}

#[test]
fn panic_discards_queued_and_sustained_notes_but_keeps_transpose() {
    let (mut player, mut a, mut b) = setup();
    let mut out = [0.0; 1024];
    let now = Instant::now();
    let early = now - Duration::from_millis(20);
    a.capture(early, &[0x90, 60, 127]);
    a.capture(early, &[0xb0, 64, 127]);
    a.capture(early, &[0x90, 60, 0]);
    player.render(&mut out, now);
    assert!(peak(&out) > 0.0);
    b.capture(now, &[0x90, 69, 127]);
    player.controls.panic.trigger();
    player.controls.transpose.store(2, Ordering::Release);
    player.render(&mut out, now);
    assert_eq!(peak(&out), 0.0);
    a.capture(now, &[0x90, 48, 127]); // A producer finishing a pre-Panic write.
    b.capture(now + Duration::from_millis(1), &[0x90, 69, 127]);
    player.render(&mut out, now + Duration::from_millis(20));
    assert!(peak(&out) > 0.0);
    assert_eq!(player.engine.held_presses(), 1);
    assert_eq!(
        player.engine.events(1)[0].message,
        Message::NoteOn {
            key: 71,
            velocity: 127
        }
    );
}

#[test]
fn full_input_cannot_replay_old_audio_or_drop_another_keyboard() {
    let (mut player, mut a, mut b) = setup();
    let mut out = [0.0; 1024];
    let now = Instant::now();
    let at = now - Duration::from_secs(1);
    a.capture(at, &[0x90, 60, 127]);
    player.render(&mut out, now);
    for _ in 0..midi::CAPACITY {
        a.capture(at, &[0xb0, 64, 127]);
    }
    a.capture(at, &[0x80, 60, 0]);
    b.capture(at, &[0x90, 69, 127]);
    player.render(&mut out, now);
    assert!((peak(&out) - 0.025).abs() < 0.0001);
    assert_eq!(player.engine.held_presses(), 1);
    assert!(!player.engine.is_connected(player.keyboards[0].connection));
}

// Read a complete snapshot before changing the sound being recorded.
#[cfg(target_os = "linux")]
pub(super) fn read_meters(
    console: &mut std::process::ChildStdin,
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
    last_bus: &str,
) -> String {
    use std::io::Write;
    writeln!(console, "meters").unwrap();
    let end = format!("Output {last_bus} · pair ");
    let mut report = String::new();
    for line in lines {
        let line = line.unwrap();
        println!("{line}");
        if line.starts_with("Meters ·") || !report.is_empty() {
            report.push_str(&line);
            report.push('\n');
            if line.starts_with(&end) || line.starts_with("No recent audio block") {
                return report;
            }
        }
    }
    panic!("Player exited during meter reading");
}

/// The script provisions and records the isolated stereo sink. Keep this
/// separate from the tests that can run on an ordinary desktop.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "only run through scripts/check-pipewire.sh --play"]
fn private_keyboard_performance() {
    use crate::midi::virtual_ports::keyboard;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let binary = std::env::var("RINDRA_TEST_PLAYER").expect("Use scripts/check-pipewire.sh --play");
    let (a, mut first) = keyboard("left");
    let (b, mut second) = keyboard("right");
    let adapter = std::env::var_os("RINDRA_TEST_MCP");
    let mut child = Command::new(binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            "--frames",
            "128",
            "--bus",
            "monitor",
            "phones",
            "--send",
            "1",
            "phones",
            "0",
            "--send",
            "2",
            "phones",
            "0",
            "--master",
            "main",
            "-20",
            "--mix",
            "phones",
        ])
        .args(adapter.as_ref().map(|_| "--inspect"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut console = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut socket = None;
    loop {
        let line = lines.next().expect("Player exited during startup").unwrap();
        println!("{line}");
        if let Some(path) = line.strip_prefix("Read-only inspection · rindra-mcp ") {
            socket = Some(path.to_owned());
        }
        if line.starts_with("Sine instrument") {
            break;
        }
    }
    assert_eq!(adapter.is_some(), socket.is_some());
    let inspect = || {
        adapter
            .as_ref()
            .map(|binary| inspection::Client::connect(binary, socket.as_deref().unwrap()))
    };
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    pause(300);
    first.send(&[0x90, 69, 127]).unwrap();
    first.send(&[0xb0, 64, 127]).unwrap();
    pause(60);
    first.send(&[0x80, 69, 0]).unwrap();
    pause(300);
    let held = read_meters(&mut console, &mut lines, "phones");
    assert!(held.contains("MIDI 1 · Ch 1 · note off 69"));
    assert!(held.contains("Instrument 1 · input 1 · L -32.0 dBFS"));
    assert!(held.contains("Output main · unassigned"));
    if let Some(mut client) = inspect() {
        client.check_held_note(&mut console, &mut lines);
        // Kill the assistant side while the first keyboard still sustains A4.
        client.kill();
    }
    second.send(&[0x9f, 81, 127]).unwrap();
    pause(350);
    read_meters(&mut console, &mut lines, "phones");
    drop(first);
    pause(500);
    let lost = read_meters(&mut console, &mut lines, "phones");
    assert!(lost.contains("MIDI 1 · disconnected"));
    assert!(lost.contains("Instrument 1 · input 1 · offline"));
    writeln!(console, "send 2 phones -20").unwrap();
    pause(300);
    let quiet = read_meters(&mut console, &mut lines, "phones");
    assert!(quiet.contains("Instrument 2 · input 2 · L -32.0 dBFS"));
    writeln!(console, "master phones mute").unwrap();
    pause(300);
    let muted = read_meters(&mut console, &mut lines, "phones");
    assert!(muted.contains("muted · silent"));
    if let Some(mut client) = inspect() {
        client.check_revocation(&mut console, &mut lines);
    }
    writeln!(console, "send 2 phones 0").unwrap();
    writeln!(console, "master phones unmute").unwrap();
    pause(300);
    read_meters(&mut console, &mut lines, "phones");
    writeln!(console, "panic").unwrap();
    pause(300);
    let reset = read_meters(&mut console, &mut lines, "phones");
    assert!(reset.contains("Instrument 2 · input 2 · silent"));
    writeln!(console, "transpose 12").unwrap();
    pause(100);
    second.send(&[0x9f, 69, 64]).unwrap();
    pause(300);
    let soft = read_meters(&mut console, &mut lines, "phones");
    assert!(soft.contains("MIDI 2 · Ch 16 · note on 69 · velocity 64"));
    second.send(&[0x9f, 69, 0]).unwrap();
    pause(250);
    writeln!(console, "quit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(child.wait().unwrap().success());
}

// Worker::step can also return when idle. Require a real request even
// when we expect a block without MIDI events.
pub(super) fn worker_block(
    worker: &mut rindra_transport::Worker,
    channel: u8,
    level: f32,
) -> (Ticket, Vec<Message>) {
    let mut block = None;
    worker
        .step(|ticket, events, audio| {
            assert!(events.iter().all(|event| event.channel == channel));
            block = Some((ticket, events.iter().map(|event| event.message).collect()));
            audio.fill([level; 2]);
            Ok(())
        })
        .unwrap();
    block.expect("missing worker request")
}

struct SimulatedRack {
    player: Player,
    inputs: Vec<midi::Writer>,
    workers: Vec<rindra_transport::Worker>,
}

impl SimulatedRack {
    fn new(setup: &str) -> Self {
        let args: Vec<_> = setup.split_whitespace().map(String::from).collect();
        Self::from_options(&mut options::Options::parse(&args).unwrap(), 2)
    }

    fn from_options(options: &mut options::Options<'_>, channels: usize) -> Self {
        let (mut inputs, readers): (Vec<_>, Vec<_>) =
            options.ids.iter().map(|_| midi::pipe()).unzip();
        for (i, writer) in inputs.iter_mut().enumerate() {
            options.midi_controls.connect(i, writer, &options.mix);
        }
        let (instruments, workers): (Vec<_>, Vec<_>) = options
            .layers
            .iter()
            .map(|spec| {
                let (remote, worker) = crate::plugins::live::simulated(8);
                (Instrument::plugin(spec, Some(Box::new(remote))), worker)
            })
            .unzip();
        let player = Player::prepare(
            48000,
            readers,
            Controls::with_midi(&options.midi_controls),
            instruments,
            8,
            options.routing.bind(channels).unwrap(),
        )
        .unwrap();
        Self {
            player,
            inputs,
            workers,
        }
    }

    fn block<const N: usize>(&mut self, shift: i8, midi: &[[u8; 3]], expected: [&[Message]; N]) {
        let now = Instant::now();
        self.player
            .controls
            .transpose
            .store(shift, Ordering::Release);
        for bytes in midi {
            self.inputs[0].capture(now, bytes);
        }
        self.check(16, expected);
    }

    fn check<const N: usize>(&mut self, channel: u8, expected: [&[Message]; N]) {
        self.player.block(Instant::now(), 8).unwrap();
        assert_eq!(self.workers.len(), expected.len());
        for (index, (worker, messages)) in self.workers.iter_mut().zip(expected).enumerate() {
            let (_, received) = worker_block(worker, channel, 0.0);
            assert_eq!(received, messages, "layer {}", index + 1);
        }
    }
}

#[test]
fn shared_pedal_follows_its_controller_and_channel_without_moving_notes() {
    use Message::{NoteOff, NoteOn, Sustain};

    let mut rack = SimulatedRack::new(
        "stage upper --vst3 piano --vst3 organ --input 2 --pedal 1 \
         --vst3 bass --input 2 --pedal off --vst3 strings --input 2",
    );
    let now = Instant::now();
    rack.inputs[0].capture(now, &[0xbf, 64, 64]);
    rack.inputs[1].capture(now, &[0x9f, 60, 85]);
    let on = NoteOn {
        key: 60,
        velocity: 85,
    };
    rack.check(16, [&[Sustain(64)], &[Sustain(64), on], &[on], &[on]]);

    // Channel 1 can go down and up while 16 stays held. Only strings
    // listen to the second keyboard's pedal.
    rack.inputs[0].capture(now, &[0xb0, 64, 70]);
    rack.inputs[1].capture(now, &[0xb0, 64, 99]);
    rack.inputs[0].capture(now, &[0xb0, 64, 63]);
    let edges: &[Message] = &[Sustain(70), Sustain(63)];
    rack.check(1, [edges, edges, &[], &[Sustain(99)]]);

    // Key release is immediate even under sustain. Losing the stage
    // keyboard lifts its shared pedal but leaves the upper key held.
    rack.inputs[1].capture(now, &[0x9f, 60, 0]);
    rack.inputs[1].capture(now, &[0x9f, 60, 85]);
    let repeat: &[Message] = &[
        NoteOff {
            key: 60,
            velocity: 0,
        },
        on,
    ];
    rack.check(16, [&[], repeat, repeat, repeat]);
    rack.player.keyboards[0].reader.stop();
    rack.player.block(Instant::now(), 8).unwrap();
    assert!(rack.player.instruments[0].ticket.is_none());
    assert_eq!(worker_block(&mut rack.workers[1], 16, 0.0).1, [Sustain(0)]);
    for worker in &mut rack.workers[2..] {
        assert!(worker_block(worker, 16, 0.0).1.is_empty());
    }
    assert_eq!(rack.player.engine.held_presses(), 1);
    rack.inputs[1].capture(now, &[0x8f, 60, 50]);
    rack.player.block(Instant::now(), 8).unwrap();
    for worker in &mut rack.workers[1..] {
        assert_eq!(
            worker_block(worker, 16, 0.0).1,
            [NoteOff {
                key: 60,
                velocity: 50
            }]
        );
    }
    rack.inputs[1].capture(now, &[0xb0, 64, 0]);
    rack.player.block(Instant::now(), 8).unwrap();
    assert_eq!(worker_block(&mut rack.workers[3], 1, 0.0).1, [Sustain(0)]);
    assert_eq!(rack.player.engine.held_presses(), 0);
}

#[test]
fn pedal_only_controller_can_disconnect_without_disabling_an_instrument() {
    let mut rack = SimulatedRack::new("keys foot --vst3 piano --pedal 2");
    let now = Instant::now();
    rack.inputs[1].capture(now, &[0x90, 60, 80]);
    rack.inputs[1].capture(now, &[0x80, 60, 0]);
    rack.inputs[1].capture(now, &[0xb0, 64, 100]);
    rack.check(1, [&[Message::Sustain(100)]]);
    rack.player.keyboards[1].reader.stop();
    rack.check(1, [&[Message::Sustain(0)]]);
    rack.inputs[0].capture(now, &[0xb0, 64, 127]);
    rack.inputs[0].capture(now, &[0x90, 60, 80]);
    rack.check(
        1,
        [&[Message::NoteOn {
            key: 60,
            velocity: 80,
        }]],
    );
}

#[test]
fn physical_splits_and_velocity_select_workers_before_per_layer_transpose() {
    let mut rack = SimulatedRack::new(
        "kb --vst3 bass.vst3 --keys 0 60 \
        --vst3 piano.vst3 --velocity 80 127 --keys 60 127 \
        --vst3 organ.vst3 --layer-transpose off \
        --vst3 pad.vst3 --layer-transpose -12",
    );
    let on = |key, velocity| Message::NoteOn { key, velocity };
    let off = |key| Message::NoteOff { key, velocity: 0 };
    // The fixed octave down would put key 0 below MIDI range. Only that
    // destination skips the note, including the corresponding release.
    rack.block(
        0,
        &[[0x9f, 0, 1], [0x9f, 60, 79], [0x9f, 127, 127]],
        [
            &[on(0, 1), on(60, 79)],
            &[on(127, 127)],
            &[on(0, 1), on(60, 79), on(127, 127)],
            &[on(48, 79), on(115, 127)],
        ],
    );
    // Releases still use the original pitches and the original destinations.
    rack.block(
        12,
        &[[0x8f, 0, 0], [0x9f, 60, 0], [0x8f, 127, 0]],
        [
            &[off(0), off(60)],
            &[off(127)],
            &[off(0), off(60), off(127)],
            &[off(48), off(115)],
        ],
    );
    // Physical C4 reaches both split layers at velocity 80. The global
    // shift takes 127 out of range for piano but leaves organ and pad alone.
    rack.block(
        12,
        &[
            [0x9f, 59, 80],
            [0x9f, 60, 80],
            [0x9f, 61, 80],
            [0x9f, 127, 80],
        ],
        [
            &[on(71, 80), on(72, 80)],
            &[on(72, 80), on(73, 80)],
            &[on(59, 80), on(60, 80), on(61, 80), on(127, 80)],
            &[on(47, 80), on(48, 80), on(49, 80), on(115, 80)],
        ],
    );
    rack.block(
        -12,
        &[[0x8f, 59, 0], [0x8f, 60, 0], [0x8f, 61, 0], [0x8f, 127, 0]],
        [
            &[off(71), off(72)],
            &[off(72), off(73)],
            &[off(59), off(60), off(61), off(127)],
            &[off(47), off(48), off(49), off(115)],
        ],
    );
    assert_eq!(rack.player.engine.held_presses(), 0);
}

#[test]
fn layered_velocity_changes_only_matching_attacks_and_keeps_each_release() {
    let mut rack = SimulatedRack::new(
        "kb --vst3 piano.vst3 --gain -9 \
         --vst3 strings.vst3 --gain -18 --keys 60 127 --velocity 80 127 --velocity-ramp 110 \
         --vst3 pad.vst3 --keys 60 60 --velocity 80 90 --velocity-curve fixed 96",
    );
    let on = |key, velocity| Message::NoteOn { key, velocity };
    let off = |key, velocity| Message::NoteOff { key, velocity };
    // Repeated strikes of physical C4 have different destinations. Each release
    // belongs to the oldest remaining press, even after the global shift.
    rack.block(
        0,
        &[[0x9f, 60, 79], [0x9f, 60, 80], [0x9f, 60, 90]],
        [
            &[on(60, 79), on(60, 80), on(60, 90)],
            &[on(60, 1), on(60, 37)],
            &[on(60, 96), on(60, 96)],
        ],
    );
    rack.block(12, &[[0x9f, 60, 0]], [&[off(60, 0)], &[], &[]]);
    let releases: &[Message] = &[off(60, 55), off(60, 0)];
    rack.block(12, &[[0x8f, 60, 55], [0x9f, 60, 0]], [releases; 3]);
    // B3 stays below the physical split. At and above the end of the ramp,
    // strings and piano receive the same attack.
    rack.block(
        12,
        &[[0x9f, 59, 127], [0x9f, 60, 110], [0x9f, 61, 127]],
        [
            &[on(71, 127), on(72, 110), on(73, 127)],
            &[on(72, 110), on(73, 127)],
            &[],
        ],
    );
    rack.block(
        0,
        &[[0x9f, 59, 0], [0x9f, 60, 0], [0x9f, 61, 0]],
        [
            &[off(71, 0), off(72, 0), off(73, 0)],
            &[off(72, 0), off(73, 0)],
            &[],
        ],
    );
    assert_eq!(rack.player.engine.held_presses(), 0);
}

#[test]
fn stalled_layer_cannot_stop_or_retime_a_healthy_layer_on_the_same_input() {
    let (mut source, reader) = midi::pipe();
    let (live, mut worker) = crate::plugins::live::simulated(8);
    let (stalled, _unresponsive) = crate::plugins::live::simulated(8);
    let instruments = vec![live, stalled]
        .into_iter()
        .map(|r| Instrument::new(0, Sound::Plugin(Some(Box::new(r))), Velocity::default()))
        .collect();
    let routing = mix::Mix::stereo([-6.0206; 2]).resolve(2, &[]).unwrap();
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        instruments,
        8,
        routing.bind(2).unwrap(),
    )
    .unwrap();
    let now = Instant::now();
    let mut output = [0.0; 16];
    for index in 0..20 {
        if index == 1 || index == 13 {
            source.capture(now, &[0x90, 60, 100]);
        } else if index == 11 {
            source.capture(now, &[0x80, 60, 0]);
        }
        player.render(&mut output, now);
        let expected = index as f32 / 200.0;
        assert!(output.iter().all(|s| (*s - expected).abs() < 1e-6));
        worker
            .step(|ticket, events, buffer| {
                assert_eq!(ticket.start, index * 8);
                assert_eq!(events.len(), usize::from(matches!(index, 1 | 11 | 13)));
                buffer.fill([(index + 1) as f32 / 100.0; 2]);
                Ok(())
            })
            .unwrap();
    }
    assert!(player.engine.is_connected(player.keyboards[0].connection));
    assert_eq!(player.engine.skipped_layers().count(), 16);
    assert!(!player.controls.failed.load(Ordering::Acquire));
}

#[test]
fn stereo_playback_uses_only_the_rack_main_levels() {
    use rindra_core::Bus;

    let (_source, reader) = midi::pipe();
    let (piano, mut first) = crate::plugins::live::simulated(4);
    let (pad, mut second) = crate::plugins::live::simulated(4);
    let instruments = [piano, pad]
        .into_iter()
        .map(|remote| {
            Instrument::new(
                0,
                Sound::Plugin(Some(Box::new(remote))),
                Velocity::default(),
            )
        })
        .collect();
    let routing = mix::Mix::stereo([-12.0, -18.0]).resolve(2, &[]).unwrap();
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        instruments,
        4,
        routing.bind(2).unwrap(),
    )
    .unwrap();
    assert!(player.engine.set_send_mute(0, Bus::MONITOR, true));
    let now = Instant::now();
    let mut data = [9.0f32; 8];
    player.render(&mut data, now);
    assert_eq!(data, [0.0; 8]);
    for (worker, stereo) in [(&mut first, [0.25, -0.125]), (&mut second, [-0.125, 0.5])] {
        worker
            .step(|_, _, samples| {
                samples.fill(stereo);
                Ok(())
            })
            .unwrap();
    }
    player.render(&mut data, now);
    // Use the original player conversion for a sample-for-sample comparison.
    let piano = 10.0f32.powf(-12.0 / 20.0);
    let pad = 10.0f32.powf(-18.0 / 20.0);
    let expected = [0.25 * piano - 0.125 * pad, -0.125 * piano + 0.5 * pad];
    assert_eq!(data.as_chunks::<2>().0, &[expected; 4]);
}

#[test]
fn live_group_edits_ramp_at_the_boundary_and_preserve_muted_levels() {
    let args: Vec<_> = "kb --vst3 piano.vst3 --gain 0 --bus group keys --send 1 main off \
        --send 1 keys 0 --send keys main 0 --master monitor mute"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let (_input, reader) = midi::pipe();
    let (remote, mut worker) = crate::plugins::live::simulated(4);
    let instrument = Instrument::new(
        0,
        Sound::Plugin(Some(Box::new(remote))),
        Velocity::default(),
    );
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        vec![instrument],
        4,
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = mix::Controller::attach(&mut player);
    let mut render = || {
        let mut output = [0.0f32; 8];
        player.render(&mut output, Instant::now());
        worker
            .step(|_, _, samples| {
                samples.fill([0.125, -0.125]);
                Ok(())
            })
            .unwrap();
        std::array::from_fn::<_, 4, _>(|i| output[2 * i])
    };
    assert_eq!(render(), [0.0; 4]);
    assert_eq!(render(), [0.125; 4]);
    mixer.command(&mut options, "master keys mute").unwrap();
    assert_eq!(render(), [0.09375, 0.0625, 0.03125, 0.0]);
    mixer.command(&mut options, "master keys -20").unwrap();
    assert_eq!(render(), [0.0; 4]);
    mixer.command(&mut options, "master keys unmute").unwrap();
    mixer
        .command(&mut options, "master monitor unmute")
        .unwrap();
    mixer.command(&mut options, "send 1 monitor -30").unwrap();
    let ramp = render();
    assert!(ramp.windows(2).all(|pair| pair[0] < pair[1]));
    assert!((ramp[3] - 0.0125).abs() < 1e-6);
    mixer.command(&mut options, "send 1 keys mute").unwrap();
    assert_eq!(render()[3], 0.0);
    mixer.command(&mut options, "send 1 keys -20").unwrap();
    mixer.command(&mut options, "send 1 keys unmute").unwrap();
    assert!((render()[3] - 0.00125).abs() < 1e-6);
}

#[test]
fn selected_monitor_plays_alone_and_busy_or_invalid_controls_cannot_change_the_snapshot() {
    let args: Vec<_> = "kb --bus monitor drummer --send 1 drummer -20 --mix drummer"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let (mut input, reader) = midi::pipe();
    let mut player = Player::new(
        48000,
        vec![reader],
        Arc::default(),
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = mix::Controller::attach(&mut player);
    let now = Instant::now();
    input.capture(now - Duration::from_secs(1), &[0x90, 69, 127]);
    let mut output = [0.0f32; 1024];
    player.render(&mut output, now);
    assert!((peak(&output) - 0.0025).abs() < 1e-6);

    let original = options.mix.clone();
    for cmd in [
        "send 1 main NaN",
        "send 1 drummer off",
        "send 1 drummer 1",
        "send 2 drummer mute",
        "send return main 0",
        "master missing mute",
        "master drummer -3 extra",
        "mix main",
        "master main -61",
    ] {
        assert!(mixer.command(&mut options, cmd).is_err(), "{cmd}");
    }
    assert_eq!(options.mix, original);
    for _ in 0..32 {
        mixer.command(&mut options, "master main mute").unwrap();
    }
    let accepted = options.mix.clone();
    assert!(mixer.command(&mut options, "master drummer mute").is_err());
    assert_eq!(options.mix, accepted);
    player.render(&mut output, now);
    assert!((peak(&output) - 0.0025).abs() < 1e-6);
    mixer.command(&mut options, "master drummer mute").unwrap();
    player.render(&mut output, now);
    player.render(&mut output, now);
    assert_eq!(peak(&output), 0.0);
}

#[test]
fn one_worker_block_drives_distinct_pairs_once_and_preserves_stereo_order() {
    let args: Vec<_> = "kb --vst3 piano.vst3 --gain 0 --send 1 monitor -20 \
        --bus output record --send 1 record -40 --pair 3 main --pair 1 record --pair 2 monitor"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    assert!(options.routing.bind(5).is_err());
    let (_input, reader) = midi::pipe();
    let (remote, mut worker) = crate::plugins::live::simulated(4);
    let instrument = Instrument::new(
        0,
        Sound::Plugin(Some(Box::new(remote))),
        Velocity::default(),
    );
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        vec![instrument],
        4,
        options.routing.bind(6).unwrap(),
    )
    .unwrap();
    let mut controller = mix::Controller::attach(&mut player);
    let mut data = [1.0f32; 24];
    for i in 0..4 {
        if i == 2 {
            controller
                .command(&mut options, "master monitor mute")
                .unwrap();
        }
        player.render(&mut data, Instant::now());
        worker
            .step(|ticket, _, samples| {
                assert_eq!(ticket.start, 4 * i);
                samples.fill([0.5, -0.125]);
                Ok(())
            })
            .unwrap();
        if i == 0 {
            assert_eq!(data, [0.0; 24]);
            continue;
        }
        for (n, frame) in data.as_chunks::<6>().0.iter().enumerate() {
            let ramp = match i {
                1 => 1.0,
                2 => (3 - n) as f32 / 4.0,
                _ => 0.0,
            };
            // Only Main clips. Its clamp and the Monitor ramp must leave
            // the quieter recording bus unchanged.
            let expected = [0.005, -0.00125, 0.05 * ramp, -0.0125 * ramp, 0.25, -0.125];
            for (&actual, expected) in frame.iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn sparse_pair_assignment_clears_unused_channels_and_rejects_partial_frames() {
    let args = ["kb", "--pair", "2", "monitor"].map(String::from);
    let options = options::Options::parse(&args).unwrap();
    assert!(options.routing.bind(2).is_err());
    let (mut input, reader) = midi::pipe();
    let mut player = Player::new(
        48000,
        vec![reader],
        Arc::default(),
        options.routing.bind(7).unwrap(),
    )
    .unwrap();
    let now = Instant::now();
    input.capture(now - Duration::from_secs(1), &[0x90, 69, 127]);
    let mut total = 0;
    for frames in [128, 13, 257, 96] {
        let mut data = vec![i16::MAX; frames * 7];
        player.render(&mut data, now);
        total += frames;
        assert_eq!(player.engine.sample(), total as u64);
        assert!(data.iter().any(|&v| v != 0));
        for &[a, b, l, r, c, d, e] in data.as_chunks::<7>().0 {
            assert_eq!([a, b, c, d, e], [0; 5]);
            assert_eq!(l, r);
        }
    }
    let mut partial = [1.0f32; 15];
    player.render(&mut partial, now);
    assert_eq!(partial, [0.0; 15]);
    assert!(player.controls.failed.load(Ordering::Acquire));
    let mut after = [1.0f32; 14];
    player.render(&mut after, now);
    assert_eq!(after, [0.0; 14]);
    assert_eq!(player.engine.sample(), total as u64);
}

/// The private daemon records both sinks, removing the first during a chord.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "only run through scripts/check-pipewire.sh --pairs"]
fn private_output_pairs() {
    use crate::midi::virtual_ports::keyboard;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let binary = std::env::var("RINDRA_TEST_PLAYER").unwrap();
    let marker = std::env::var("RINDRA_TEST_MARKER").unwrap();
    let (a, mut first) = keyboard("audience");
    let (b, mut second) = keyboard("monitor");
    let pause = || std::thread::sleep(Duration::from_millis(300));
    for (id, main, monitor) in [
        ("pipewire:rindra-test-sink", "1", "2"),
        ("pipewire:rindra-spare", "2", "1"),
    ] {
        let mut player = Command::new(&binary)
            .args([
                "play", id, &a, &b, "--frames", "128", "--send", "1", "monitor", "off", "--send",
                "2", "main", "off", "--pair", main, "main", "--pair", monitor, "monitor",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut console = player.stdin.take().unwrap();
        let mut lines = BufReader::new(player.stdout.take().unwrap()).lines();
        loop {
            let line = lines
                .next()
                .expect("Player exited before opening inputs")
                .unwrap();
            println!("{line}");
            if line.starts_with("Sine instrument") {
                break;
            }
        }
        pause();
        first.send(&[0x90, 69, 127]).unwrap();
        second.send(&[0x90, 81, 127]).unwrap();
        pause();
        for command in [
            "master main mute",
            "master main unmute",
            "master monitor mute",
            "master monitor unmute",
        ] {
            writeln!(console, "{command}").unwrap();
            pause();
            let snapshot = read_meters(&mut console, &mut lines, "monitor");
            for (bus, pair) in [("main", main), ("monitor", monitor)] {
                let row = snapshot
                    .lines()
                    .find(|line| line.starts_with(&format!("Output {bus} · pair {pair} ")))
                    .unwrap();
                if command == format!("master {bus} mute") {
                    assert!(row.ends_with("muted · silent"), "{row}");
                } else {
                    assert!(row.ends_with("L -32.0 dBFS · R -32.0 dBFS"), "{row}");
                }
            }
        }
        let disconnect = id == "pipewire:rindra-test-sink";
        if disconnect {
            std::fs::write(&marker, b"remove").unwrap();
        } else {
            writeln!(console, "quit").unwrap();
        }
        let result = player.wait_with_output().unwrap();
        let error = String::from_utf8_lossy(&result.stderr);
        println!("{error}");
        assert_eq!(result.status.success(), !disconnect);
        if disconnect {
            assert!(error.contains("stopped responding") || error.contains("Output lost"));
        }
        let report = lines.collect::<Result<Vec<_>, _>>().unwrap().join("\n");
        println!("{report}");
        assert!(report.contains("128–128 frames"));
        assert!(report.contains(" · 0 over budget · 0 reported xruns"));
    }
}
