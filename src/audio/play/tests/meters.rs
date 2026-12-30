use super::super::meters::Meters;
use super::*;

fn sine<'a>(
    args: &'a [String],
    channels: usize,
) -> (options::Options<'a>, Player, midi::Writer, Meters) {
    let mut options = options::Options::parse(args).unwrap();
    let (mut writer, reader) = midi::pipe();
    options.midi_controls.connect(0, &mut writer, &options.mix);
    let mut player = Player::new(
        48000,
        vec![reader],
        Controls::with_midi(&options.midi_controls),
        options.routing.bind(channels).unwrap(),
    )
    .unwrap();
    let meters = Meters::attach(&mut player);
    (options, player, writer, meters)
}

#[test]
fn a_sustained_note_outlasts_midi_activity_and_panic_clears_the_audio_history() {
    let args = ["keys", "--mix", "monitor", "--panic-cc", "1", "16", "83"].map(String::from);
    let (options, mut player, mut keys, mut meters) = sine(&args, 2);
    let start = Instant::now();
    keys.capture(start, &[0x9f, 69, 127]);
    let report = meters.report(&options, start);
    assert!(report.contains("MIDI 1 · Ch 16 · note on 69 · velocity 127"));
    assert!(report.contains("No recent audio block"));
    keys.capture(start, &[0xbf, 64, 127]);
    assert!(
        meters
            .report(&options, start)
            .contains("sustain down · value 127")
    );
    keys.capture(start, &[0x9f, 69, 0]);
    player.block(start, 512).unwrap();
    assert!(meters.report(&options, start).contains("note off 69"));
    let now = start + Duration::from_secs(1);
    player.block(now, 512).unwrap();
    let held = meters.report(&options, now);
    assert!(held.contains("MIDI 1 · idle"));
    assert!(held.contains("Instrument 1 · input 1 · L -32.0 dBFS · R -32.0 dBFS"));
    assert!(held.contains("Output main · unassigned"));
    assert!(held.contains("Output monitor · pair 1 (channels 1–2) · L -32.0 dBFS"));
    keys.capture(now, &[0xbf, 83, 127]);
    // A request before the first reset block must not revive the old peaks.
    assert!(
        meters
            .report(&options, now)
            .contains("No recent audio block")
    );
    player.block(now, 512).unwrap();
    let reset = meters.report(&options, now);
    assert!(reset.contains("MIDI 1 · Ch 16 · CC 83 · value 127"));
    assert!(reset.contains("Instrument 1 · input 1 · silent"));
    assert!(reset.contains("Output monitor · pair 1 (channels 1–2) · silent"));
    assert!(!reset.contains("dBFS"));
}

#[test]
fn master_mute_reports_the_ramp_then_silence_without_hiding_monitor_or_instrument() {
    let args = [
        "keys", "--pair", "2", "main", "--pair", "1", "monitor", "--master", "monitor", "-6",
    ]
    .map(String::from);
    let (mut options, mut player, mut keys, mut meters) = sine(&args, 4);
    let mut mixer = mix::Controller::attach(&mut player);
    let at = Instant::now();
    let now = at + Duration::from_millis(15);
    keys.capture(at, &[0x90, 69, 127]);
    player.block(now, 512).unwrap();
    mixer.command(&mut options, "master main mute").unwrap();
    // The control edit is queued. The last rendered block still had Main.
    let before = meters.report(&options, now);
    assert!(before.contains("Output main · pair 2 (channels 3–4) · L -32.0 dBFS"));
    player.block(now, 512).unwrap();
    let ramp = meters.report(&options, now);
    assert!(ramp.contains("Output main · pair 2 (channels 3–4) · muted · L "));
    player.block(now, 512).unwrap();
    let muted = meters.report(&options, now);
    assert!(muted.contains("Output main · pair 2 (channels 3–4) · muted · silent"));
    assert!(muted.contains("Output monitor · pair 1 (channels 1–2) · L -38.0 dBFS · R -38.0 dBFS"));
    assert!(muted.contains("Instrument 1 · input 1 · L -32.0 dBFS · R -32.0 dBFS"));
}

#[test]
fn stereo_peaks_follow_sends_and_device_ceiling_and_expire_in_wall_time() {
    let args: Vec<_> =
        "keys --vst3 piano --gain 0 --send 1 main -12 --pair 1 main --pair 2 monitor"
            .split_whitespace()
            .map(String::from)
            .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 4);
    let mut meters = Meters::attach(&mut rack.player);
    let at = Instant::now();
    rack.player.block(at, 8).unwrap();
    rack.workers[0]
        .step(|_, _, audio| {
            audio.fill([0.0; 2]);
            audio[1][0] = -0.5;
            audio[7][1] = 0.125;
            Ok(())
        })
        .unwrap();
    let mut output = [0f32; 32];
    rack.player.render(&mut output, at);
    assert_eq!(output[6], -0.25);
    assert_eq!(output[31], 0.125);
    let active = meters.report(&options, at);
    assert!(
        active.contains("Instrument 1 · input 1 · L -6.0 dBFS · R -18.1 dBFS"),
        "{active}"
    );
    assert!(active.contains("Output main · pair 1 (channels 1–2) · L -18.0 dBFS · R -30.1 dBFS"));
    assert!(active.contains(
        "Output monitor · pair 2 (channels 3–4) · L -12.0 dBFS · R -18.1 dBFS · limited"
    ));
    worker_block(&mut rack.workers[0], 1, 0.0);
    // A short callback must ignore the previous block's right-channel tail.
    let later = at + Duration::from_millis(199);
    rack.player.block(later, 4).unwrap();
    assert_eq!(meters.report(&options, later), active);
    let expired = meters.report(&options, later + Duration::from_millis(1));
    assert_eq!(expired.matches(" · silent").count(), 3);
    let stalled = meters.report(&options, later + Duration::from_millis(200));
    assert!(stalled.contains("No recent audio block"));
}

#[test]
fn a_slow_meter_reader_never_blocks_audio_and_recovers_on_fresh_data() {
    let args = ["keys".to_string()];
    let (options, mut player, mut keys, mut meters) = sine(&args, 2);
    let mut at = Instant::now();
    keys.capture(at, &[0x90, 69, 127]);
    let mut data = [0.0f32; 256];
    for _ in 0..128 {
        at += Duration::from_millis(3);
        player.render(&mut data, at);
        assert!(peak(&data) > 0.0);
    }
    assert!(
        meters
            .report(&options, at)
            .contains("No recent audio block")
    );
    player.render(&mut data, at);
    assert!(meters.report(&options, at).contains("dBFS"));
    assert!(!player.controls.failed.load(Ordering::Acquire));
}

#[test]
fn inputs_report_filtered_notes_and_learn_controls_independently_until_disconnect() {
    let args: Vec<_> = "keys foot --controller 2 --vst3 organ --keys 60 80"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut meters = Meters::attach(&mut rack.player);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    mixer.command(&mut options, "learn 1").unwrap();
    let at = Instant::now();
    rack.inputs[0].capture(at, &[0x92, 48, 110]);
    rack.inputs[1].capture(at, &[0xbf, 21, 95]);
    for ignored in [&[0x90, 80][..], &[0xf8], &[0xb0, 120, 0], &[0x90, 48, 128]] {
        rack.inputs[1].capture(at, ignored);
    }
    rack.check(3, [&[]]);
    let report = meters.report(&options, at);
    assert!(report.contains("MIDI 1 · Ch 3 · note on 48 · velocity 110"));
    assert!(report.contains("MIDI 2 · Ch 16 · CC 21 · value 95"));
    assert!(report.contains("Instrument 1 · input 1 · silent"));
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    rack.player.keyboards[0].reader.stop();
    rack.player.block(at, 8).unwrap();
    let lost = meters.report(&options, at);
    assert!(lost.contains("MIDI 1 · disconnected"));
    assert!(lost.contains("MIDI 2 · Ch 16 · CC 21 · value 95"));
    assert!(lost.contains("Instrument 1 · input 1 · offline"));
}
