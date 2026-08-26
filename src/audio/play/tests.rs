use super::*;
use rindra_core::Message;
use std::time::Duration;

fn setup() -> (Player, midi::Writer, midi::Writer) {
    let (a, first) = midi::pipe();
    let (b, second) = midi::pipe();
    let player = Player::new(48000, vec![first, second], Arc::default()).unwrap();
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
    player.instruments[0].reader.stop();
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
    assert!(!player.engine.is_connected(player.instruments[0].connection));
}
