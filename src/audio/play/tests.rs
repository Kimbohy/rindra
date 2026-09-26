use super::*;
use rindra_core::Message;
use std::time::Duration;

fn setup() -> (Player, midi::Writer, midi::Writer) {
    let (a, first) = midi::pipe();
    let (b, second) = midi::pipe();
    let routing = mix::Mix::stereo([0.0, 0.0]).resolve(2, "main").unwrap();
    let player = Player::new(48000, vec![first, second], Arc::default(), &routing).unwrap();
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
    player.controls.panic.store(true, Ordering::Release);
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
    let mut child = Command::new(binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            "--frames",
            "128",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut console = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    loop {
        let line = lines.next().expect("Player exited during startup").unwrap();
        println!("{line}");
        if line.starts_with("Sine instrument") {
            break;
        }
    }
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    pause(300);
    first.send(&[0x90, 69, 127]).unwrap();
    first.send(&[0xb0, 64, 127]).unwrap();
    pause(60);
    first.send(&[0x80, 69, 0]).unwrap();
    pause(300);
    second.send(&[0x9f, 81, 127]).unwrap();
    pause(350);
    drop(first);
    pause(500);
    writeln!(console, "panic").unwrap();
    pause(300);
    writeln!(console, "transpose 12").unwrap();
    pause(100);
    second.send(&[0x9f, 69, 64]).unwrap();
    pause(300);
    second.send(&[0x9f, 69, 0]).unwrap();
    pause(250);
    writeln!(console, "quit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(child.wait().unwrap().success());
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
    let routing = mix::Mix::stereo([-6.0206; 2]).resolve(2, "main").unwrap();
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        instruments,
        8,
        &routing,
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
    let routing = mix::Mix::stereo([-12.0, -18.0]).resolve(2, "main").unwrap();
    let mut player = Player::prepare(
        48000,
        vec![reader],
        Arc::default(),
        instruments,
        4,
        &routing,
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
