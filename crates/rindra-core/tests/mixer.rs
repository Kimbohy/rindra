use rindra_core::{AudioBlock, Bus, Engine, Limits, MixReport, Scene, Ticket};

const MAIN: Bus = Bus::MAIN;
const MONITOR: Bus = Bus::MONITOR;
type Stereo = [f32; 2];

fn rack() -> Engine {
    Engine::new(0, 2, vec![Scene { layers: vec![] }], Limits::default()).unwrap()
}

fn request(engine: &mut Engine, frames: usize) -> [Ticket; 2] {
    engine.process(frames as u32, &[]).unwrap();
    [0, 1].map(|i| engine.ticket(i).unwrap())
}

fn render<const N: usize>(
    engine: &mut Engine,
    piano: [Stereo; N],
    pad: [Stereo; N],
) -> ([Stereo; N], [Stereo; N]) {
    let [a, b] = request(engine, N);
    let blocks = [
        AudioBlock {
            ticket: a,
            samples: &piano,
        },
        AudioBlock {
            ticket: b,
            samples: &pad,
        },
    ];
    let mut main = [[9.0; 2]; N];
    let mut monitor = main;
    let report = engine
        .mix_with_monitor(a.start, blocks, &mut main, &mut monitor)
        .unwrap();
    assert_eq!(
        report,
        MixReport {
            mixed: 2,
            ..Default::default()
        }
    );
    (main, monitor)
}

#[test]
fn each_strip_splits_before_main_gain_and_mute() {
    let mut e = rack();
    assert!(e.set_gain(0, 0.5));
    assert!(e.set_send_mute(1, MAIN, true));
    assert!(e.set_send_gain(0, MONITOR, 0.25));
    assert!(e.set_send_gain(1, MONITOR, 0.5));
    let piano = [[1.0, -0.5]; 4];
    let pad = [[0.25, 0.75]; 4];
    let (main, monitor) = render(&mut e, piano, pad);
    assert_eq!(main, [[0.5, -0.25]; 4]);
    assert_eq!(monitor, [[0.375, 0.25]; 4]);

    assert!(e.set_send_mute(0, MAIN, true));
    assert!(e.set_send_gain(1, MAIN, 0.5));
    let (fading, headphones) = render(&mut e, piano, pad);
    assert_eq!(fading.map(|s| s[0]), [0.375, 0.25, 0.125, 0.0]);
    assert_eq!(headphones, monitor);

    // The new level set while muted takes effect on unmute.
    assert!(e.set_send_mute(1, MAIN, false));
    assert!(e.set_send_mute(0, MONITOR, true));
    let (main, monitor) = render(&mut e, piano, pad);
    assert_eq!(main.map(|s| s[0]), [0.03125, 0.0625, 0.09375, 0.125]);
    assert_eq!(monitor.map(|s| s[0]), [0.3125, 0.25, 0.1875, 0.125]);
    assert_eq!(monitor[3], main[3]);
}

#[test]
fn masters_scale_only_their_own_sum_and_reject_invalid_levels() {
    let mut e = rack();
    assert!(e.set_master_gain(MAIN, 0.25));
    assert!(e.set_master_gain(MONITOR, 0.5));
    assert!(!e.set_send_gain(2, MAIN, 0.0));
    assert!(!e.set_send_mute(2, MONITOR, true));
    for invalid in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(!e.set_send_gain(0, MONITOR, invalid));
        assert!(!e.set_master_gain(MAIN, invalid));
    }
    let piano = [[0.75, 0.25]; 2];
    let pad = [[0.25, -0.75]; 2];
    let (main, monitor) = render(&mut e, piano, pad);
    assert_eq!(main, [[0.25, -0.125]; 2]);
    assert_eq!(monitor, [[0.5, -0.25]; 2]);
    assert_eq!(e.master_muted(MONITOR), Some(false));
    e.set_master_mute(MONITOR, true);
    assert_eq!(e.master_muted(MONITOR), Some(true));
    assert_eq!(e.master_muted(MAIN), Some(false));
    let (audience, muted) = render(&mut e, piano, pad);
    assert_eq!(audience, main);
    assert_eq!(muted, [[0.25, -0.125], [0.0, 0.0]]);
}

#[test]
fn a_late_or_malformed_worker_cannot_interrupt_either_mix() {
    let mut e = rack();
    let [a, late] = request(&mut e, 2);
    let piano = [[0.5, -0.25], [0.25, 0.5]];
    let pad = [[0.25, -0.25], [f32::NAN, 1.0]];
    let mut main = [[9.0; 2]; 2];
    let mut monitor = main;
    assert!(e.set_send_gain(1, MONITOR, 0.5));
    let report = e
        .mix_with_monitor(
            0,
            [AudioBlock {
                ticket: a,
                samples: &piano,
            }],
            &mut main,
            &mut monitor,
        )
        .unwrap();
    assert_eq!(report.missing, 1);
    assert_eq!(main, piano);
    assert_eq!(monitor, piano);

    let [a, b] = request(&mut e, 2);
    let good = AudioBlock {
        ticket: b,
        samples: &pad,
    };
    let blocks = [
        AudioBlock {
            ticket: late,
            ..good
        },
        AudioBlock {
            ticket: b,
            samples: &pad[..1],
        },
        AudioBlock {
            ticket: a,
            samples: &piano,
        },
        good,
        good,
    ];
    let report = e
        .mix_with_monitor(2, blocks, &mut main, &mut monitor)
        .unwrap();
    assert_eq!(
        report,
        MixReport {
            mixed: 2,
            rejected: 3,
            missing: 0
        }
    );
    assert_eq!(main, [[0.75, -0.5], piano[1]]);
    assert_eq!(monitor, [[0.625, -0.375], piano[1]]);

    let [a, b] = request(&mut e, 2);
    e.stop(1);
    let report = e
        .mix_with_monitor(
            4,
            [
                AudioBlock {
                    ticket: a,
                    samples: &piano,
                },
                AudioBlock { ticket: b, ..good },
            ],
            &mut main,
            &mut monitor,
        )
        .unwrap();
    assert_eq!(report.rejected, 1);
    assert_eq!(main, piano);
    assert_eq!(monitor, piano);
}

#[test]
fn main_only_playback_matches_the_original_stereo_sum_across_variable_blocks() {
    let mut e = rack();
    assert!(e.set_gain(0, 0.25));
    assert!(e.set_gain(1, 0.5));
    let piano = [[0.5, -0.125]; 137];
    let pad = [[-0.125, 0.25]; 137];
    let mut out = [[9.0; 2]; 137];
    for frames in [137, 1, 64, 3] {
        let [a, b] = request(&mut e, frames);
        assert!(e.set_send_mute(1, MONITOR, frames > 1));
        let blocks = [
            AudioBlock {
                ticket: a,
                samples: &piano[..frames],
            },
            AudioBlock {
                ticket: b,
                samples: &pad[..frames],
            },
        ];
        assert_eq!(e.mix_iter(a.start, blocks, &mut out[..frames]).mixed, 2);
        assert!(out[..frames].iter().all(|&s| s == [0.0625, 0.09375]));
    }
}

#[test]
fn mismatched_buffers_clear_both_outputs_before_consuming_tickets() {
    let mut e = rack();
    let [a, _] = request(&mut e, 2);
    let piano = [[0.25, -0.25]; 2];
    let blocks = [AudioBlock {
        ticket: a,
        samples: &piano,
    }];
    let mut main = [[9.0; 2]; 2];
    let mut monitor = main;
    assert!(
        e.mix_with_monitor(0, blocks, &mut main, &mut monitor[..1])
            .is_err()
    );
    assert_eq!(main, [[0.0; 2]; 2]);
    assert_eq!(monitor[0], [0.0; 2]);
    assert_eq!(e.ticket(0), Some(a));
    e.mix_with_monitor(0, blocks, &mut main, &mut monitor)
        .unwrap();
    assert_eq!(main, piano);
    assert_eq!(monitor, piano);
}

#[test]
fn overflow_on_one_path_cannot_turn_a_muted_master_into_nan() {
    let mut e = rack();
    e.set_master_mute(MONITOR, true);
    let piano = [[f32::MAX, 0.25]];
    let (main, monitor) = render(&mut e, piano, [[f32::MAX, 0.5]]);
    assert_eq!(main, piano);
    assert_eq!(monitor, [[0.0; 2]]);
}
