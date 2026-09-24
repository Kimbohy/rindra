use rindra_core::BusKind::{Group, Monitor, Output};
use rindra_core::MixSource::ConsoleReturn;
use rindra_core::{AudioBlock, Bus, BusOutput, Engine, Limits, MixPlan, MixReport, Scene};

const MAIN: Bus = Bus::MAIN;
const MONITOR: Bus = Bus::MONITOR;
type Stereo = [f32; 2];

fn rack() -> Engine {
    Engine::new(0, 2, vec![Scene { layers: vec![] }], Limits::default()).unwrap()
}

fn pair(bus: Bus, samples: &mut [Stereo]) -> BusOutput<'_> {
    BusOutput {
        bus: Some(bus),
        samples,
    }
}

fn block<'a>(engine: &Engine, instrument: usize, samples: &'a [Stereo]) -> AudioBlock<'a> {
    AudioBlock {
        ticket: engine.ticket(instrument).unwrap(),
        samples,
    }
}

#[test]
fn groups_run_in_signal_order_and_fan_out_after_the_group_master() {
    let mut plan = MixPlan::default();
    let band = plan.add_bus(Group);
    let keys = plan.add_bus(Group);
    let side = plan.add_bus(Output);
    let drummer = plan.add_bus(Monitor);
    plan.send(band, MAIN, 0.5);
    plan.send(keys, band, 1.0);
    plan.send(0, keys, 1.0);
    plan.send(1, band, 0.25);
    plan.send(keys, side, 0.25);
    plan.send(0, MONITOR, 1.0);
    plan.send(band, drummer, 1.0);
    plan.send(ConsoleReturn, drummer, 0.5);

    let mut e = rack();
    e.prepare_mixer(&plan, 4).unwrap();
    assert!(e.set_master_gain(keys, 0.5));
    assert!(e.set_master_gain(drummer, 0.5));
    assert!(!e.set_gain(0, 1.0)); // No parallel direct path.
    let piano = [[0.5, -0.25]; 4];
    let pad = [[0.5, 0.75]; 4];
    let console = [[-0.5, 1.0]; 4];
    let mut main = [[9.0; 2]; 4];
    let mut side_out = main;
    let mut monitor = main;
    let mut drums = main;
    e.process(4, &[]).unwrap();
    let blocks = [block(&e, 0, &piano), block(&e, 1, &pad)];
    let report = e
        .mix_outputs(
            0,
            blocks,
            4,
            Some(&console),
            &mut [
                pair(drummer, &mut drums),
                pair(MAIN, &mut main),
                pair(side, &mut side_out),
                pair(MONITOR, &mut monitor),
            ],
        )
        .unwrap();
    assert_eq!(
        report,
        MixReport {
            mixed: 2,
            ..Default::default()
        }
    );
    assert_eq!(main, [[0.1875, 0.03125]; 4]);
    assert_eq!(side_out, [[0.0625, -0.03125]; 4]);
    assert_eq!(monitor, piano);
    assert_eq!(drums, [[0.0625, 0.28125]; 4]);

    // A shorter interval uses the same group buffers. Only the piano returns.
    assert!(e.set_send_mute(keys, band, true));
    e.process(2, &[]).unwrap();
    let blocks = [block(&e, 0, &piano[..2])];
    assert_eq!(e.mix_iter(4, blocks, &mut main[..2]).missing, 1);
    assert_eq!(main[..2], [[0.0625, -0.03125], [0.0; 2]]);
    e.process(4, &[]).unwrap();
    assert_eq!(e.mix(6, &[], &mut main).missing, 2);
    assert_eq!(main, [[0.0; 2]; 4]);
}

#[test]
fn a_private_return_survives_instrument_panic_and_never_reaches_an_audience_pair() {
    let mut plan = MixPlan::default();
    let audience = plan.add_bus(Output);
    let drummer = plan.add_bus(Monitor);
    plan.send(0, MAIN, 1.0);
    plan.send(0, audience, 1.0);
    plan.send(0, MONITOR, 1.0);
    plan.send(ConsoleReturn, MONITOR, 0.25);
    plan.send(ConsoleReturn, drummer, 1.0);
    let mut e = rack();
    e.prepare_mixer(&plan, 2).unwrap();
    assert!(!e.set_send_gain(ConsoleReturn, MAIN, 1.0));
    e.process(2, &[]).unwrap();
    let stale = block(&e, 0, &[[1.0; 2]; 2]);
    e.panic();
    let mut main = [[9.0; 2]; 2];
    let mut speakers = main;
    let mut monitor = main;
    let mut drums = main;
    let console = [[0.5, -0.25], [1.0, f32::INFINITY]];
    let report = e
        .mix_outputs(
            0,
            [stale],
            2,
            Some(&console),
            &mut [
                pair(MAIN, &mut main),
                pair(audience, &mut speakers),
                pair(MONITOR, &mut monitor),
                pair(drummer, &mut drums),
            ],
        )
        .unwrap();
    assert_eq!(report.rejected, 1);
    assert_eq!(main, [[0.0; 2]; 2]);
    assert_eq!(speakers, main);
    assert_eq!(monitor, [[0.125, -0.0625], [0.0; 2]]);
    assert_eq!(drums, [console[0], [0.0; 2]]);
}

#[test]
fn editing_an_unassigned_monitor_never_folds_it_into_main() {
    let mut plan = MixPlan::default();
    let drummer = plan.add_bus(Monitor);
    plan.send(ConsoleReturn, drummer, 1.0);
    let mut e = rack();
    e.prepare_mixer(&plan, 2).unwrap();
    let console = [[0.5, -0.25]; 2];
    let mut main = [[9.0; 2]; 2];
    let mut spare = main;
    for (i, bus) in [Some(drummer), None, Some(drummer), None]
        .into_iter()
        .enumerate()
    {
        let start = e.sample();
        e.process(2, &[]).unwrap();
        if i == 1 {
            assert!(e.set_send_gain(ConsoleReturn, drummer, 0.5));
        }
        e.mix_outputs(
            start,
            [],
            2,
            Some(&console),
            &mut [
                pair(MAIN, &mut main),
                BusOutput {
                    bus,
                    samples: &mut spare,
                },
            ],
        )
        .unwrap();
        assert_eq!(main, [[0.0; 2]; 2]);
        match i {
            0 => assert_eq!(spare, console),
            2 => assert_eq!(spare, [[0.25, -0.125]; 2]),
            _ => assert_eq!(spare, main),
        }
    }
}

#[test]
fn reject_cycles_and_all_public_return_paths_even_when_silent() {
    let mut e = rack();
    let mut base = MixPlan::default();
    let a = base.add_bus(Group);
    let b = base.add_bus(Group);
    let c = base.add_bus(Group);
    let side = base.add_bus(Output);
    let drummer = base.add_bus(Monitor);
    base.send(a, b, 0.5);
    base.send(b, c, 1.0);
    base.send(c, MAIN, 1.0);
    base.send(ConsoleReturn, drummer, 1.0);
    e.prepare_mixer(&base, 8).unwrap();
    for (from, to) in [
        (a.into(), a),
        (c.into(), a),
        (ConsoleReturn, MAIN),
        (ConsoleReturn, side),
        (ConsoleReturn, a),
        (drummer.into(), MAIN),
        (drummer.into(), b),
        (MONITOR.into(), side),
        (MAIN.into(), a),
    ] {
        let mut bad = base.clone();
        bad.send(from, to, 0.0);
        assert!(e.prepare_mixer(&bad, 8).is_err(), "{from:?} -> {to:?}");
    }
    let mut isolated = base.clone();
    let one = isolated.add_bus(Group);
    let two = isolated.add_bus(Group);
    isolated.send(one, two, 1.0);
    isolated.send(two, one, 1.0);
    assert!(e.prepare_mixer(&isolated, 8).is_err());
    assert!(e.set_send_gain(ConsoleReturn, drummer, 0.25));
    assert!(!e.set_send_gain(ConsoleReturn, a, 1.0));
}

#[test]
fn failed_preparation_or_output_binding_leaves_valid_routes_and_tickets_intact() {
    let mut e = rack();
    let mut plan = MixPlan::default();
    let group = plan.add_bus(Group);
    plan.send(0, group, 1.0);
    plan.send(group, MAIN, 0.5);
    e.prepare_mixer(&plan, 2).unwrap();
    let unknown = plan.clone().add_bus(Output);
    for (instrument, bus, gain) in [
        (0, group, 0.5),
        (2, MAIN, 0.0),
        (0, unknown, 1.0),
        (0, MONITOR, f32::NAN),
        (0, MAIN, -0.1),
        (0, MAIN, 1.1),
    ] {
        let mut bad = plan.clone();
        bad.send(instrument, bus, gain);
        assert!(e.prepare_mixer(&bad, 2).is_err());
    }
    assert!(e.prepare_mixer(&plan, 0).is_err());
    assert!(e.process(3, &[]).is_err());
    assert_eq!(e.sample(), 0);
    e.process(2, &[]).unwrap();
    assert!(e.prepare_mixer(&plan, 2).is_err());
    let blocks = [block(&e, 0, &[[0.5, -0.25]; 2])];
    for bus in [MAIN, group, unknown] {
        let mut main = [[9.0; 2]; 2];
        let mut other = main;
        assert!(
            e.mix_outputs(
                0,
                blocks,
                2,
                None,
                &mut [pair(MAIN, &mut main), pair(bus, &mut other)]
            )
            .is_err()
        );
        assert_eq!(main, [[0.0; 2]; 2]);
        assert_eq!(other, main);
        assert_eq!(e.ticket(0), Some(blocks[0].ticket));
    }
    let mut main = [[9.0; 2]; 2];
    assert!(
        e.mix_outputs(
            0,
            blocks,
            2,
            Some(&[[0.0; 2]]),
            &mut [pair(MAIN, &mut main)]
        )
        .is_err()
    );
    assert_eq!(main, [[0.0; 2]; 2]);
    assert_eq!(e.mix_iter(0, blocks, &mut main).mixed, 1);
    assert_eq!(main, [[0.25, -0.125]; 2]);
}

#[test]
fn a_reused_bus_number_cannot_turn_a_public_binding_into_a_monitor() {
    let old_output = MixPlan::default().add_bus(Output);
    let mut plan = MixPlan::default();
    let private = plan.add_bus(Monitor);
    plan.send(ConsoleReturn, private, 1.0);
    let mut e = rack();
    e.prepare_mixer(&plan, 1).unwrap();
    assert!(!e.set_master_mute(old_output, true));
    e.process(1, &[]).unwrap();
    let console = [[0.5, -0.5]];
    let mut out = [[9.0; 2]];
    assert!(
        e.mix_outputs(0, [], 1, Some(&console), &mut [pair(old_output, &mut out)])
            .is_err()
    );
    assert_eq!(out, [[0.0; 2]]);
    e.mix_outputs(0, [], 1, Some(&console), &mut [pair(private, &mut out)])
        .unwrap();
    assert_eq!(out, console);
}

#[test]
fn stale_intervals_cannot_replay_the_console_or_skip_a_ramp() {
    let mut plan = MixPlan::default();
    plan.send(ConsoleReturn, MONITOR, 1.0);
    let mut e = rack();
    e.prepare_mixer(&plan, 2).unwrap();
    let console = [[1.0, -1.0]; 2];
    let mut out = [[9.0; 2]; 2];
    e.process(2, &[]).unwrap();
    assert!(e.set_master_mute(MONITOR, true));
    for (start, missing) in [(2, 0), (0, 2), (0, 0)] {
        let report = e
            .mix_outputs(start, [], 2, Some(&console), &mut [pair(MONITOR, &mut out)])
            .unwrap();
        assert_eq!(report.missing, missing);
        if missing == 2 {
            assert_eq!(out, [[0.5, -0.5], [0.0; 2]]);
        } else {
            assert_eq!(out, [[0.0; 2]; 2]);
        }
    }
}

#[test]
fn many_groups_and_unassigned_mixes_share_one_worker_result() {
    let mut e = rack();
    let mut plan = MixPlan::default();
    let mut next = MAIN;
    for _ in 0..128 {
        let group = plan.add_bus(Group);
        plan.send(group, next, 1.0);
        let monitor = plan.add_bus(Monitor);
        plan.send(group, monitor, 0.25);
        next = group;
    }
    plan.send(0, next, 1.0);
    e.prepare_mixer(&plan, 137).unwrap();
    let samples = [[-0.75, 0.25]; 137];
    for frames in [137, 1, 64, 128] {
        let start = e.sample();
        e.process(frames as u32, &[]).unwrap();
        let input = block(&e, 0, &samples[..frames]);
        let mut main = [[9.0; 2]; 137];
        let report = e.mix_iter(start, [input], &mut main[..frames]);
        assert_eq!(report.mixed, 1);
        assert_eq!(main[..frames], samples[..frames]);
    }
}
