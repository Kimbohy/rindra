//! Run with RINDRA_TEST_SYNTH pointing to a trusted, single-class instrument.
use rindra_core::{Message, Output, Ticket};
use rindra_protocol::{self as wire, Reply, Request};
use rindra_transport::Host;
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
#[ignore = "requires RINDRA_TEST_SYNTH with an audible default preset"]
fn live_worker_plays_resets_and_closes() {
    let path = std::path::PathBuf::from(std::env::var_os("RINDRA_TEST_SYNTH").unwrap())
        .canonicalize()
        .unwrap();
    let launch = || {
        Command::new(env!("CARGO_BIN_EXE_rindra-worker"))
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut scan = launch();
    wire::send(scan.stdin.take().unwrap(), &Request::Scan).unwrap();
    let Reply::Classes(classes) = wire::receive(scan.stdout.take().unwrap()).unwrap() else {
        panic!("scan failed")
    };
    assert!(scan.wait().unwrap().success());
    assert_eq!(classes.len(), 1);
    let mut state: Option<Vec<u8>> = None;
    for pass in 0..2 {
        let (mut host, address) = Host::create(128).unwrap();
        let mut worker = launch();
        wire::send(
            worker.stdin.as_mut().unwrap(),
            &Request::Live {
                id: classes[0].id.clone(),
                address,
                rate: 48000,
                frames: 128,
                instrument: 0,
                patch: if pass == 0 {
                    wire::Patch::Default
                } else {
                    wire::Patch::Restore
                },
            },
        )
        .unwrap();
        if let Some(bytes) = &state {
            wire::send_state(worker.stdin.as_mut().unwrap(), bytes).unwrap();
        }
        let reply = wire::receive::<Reply>(worker.stdout.as_mut().unwrap()).unwrap();
        assert!(
            matches!(&reply,Reply::Ready{id,..} if *id==classes[0].id),
            "{reply:?}"
        );
        if pass == 0 {
            assert!(
                matches!(
                    &reply,
                    Reply::Ready {
                        capture: wire::Capture::Saved,
                        ..
                    }
                ),
                "{reply:?}"
            );
            state = Some(wire::receive_state(worker.stdout.as_mut().unwrap()).unwrap());
        } else {
            assert!(matches!(
                &reply,
                Reply::Ready {
                    capture: wire::Capture::Restored,
                    ..
                }
            ));
        }
        let mut start = pass * 97000;
        let mut peaks = [0.0f32; 3];
        for block in 0..30 {
            let generation = pass * 3 + u64::from(block >= 10);
            let mut events = vec![];
            if block == 0 || block == 20 {
                events.push(Output {
                    offset: 32,
                    channel: 1,
                    message: Message::NoteOn {
                        key: 60,
                        velocity: 96,
                    },
                });
            }
            if block == 2 || block == 25 {
                events.push(Output {
                    offset: 8,
                    channel: 1,
                    message: Message::Sustain(127),
                });
                events.push(Output {
                    offset: 20,
                    channel: 1,
                    message: Message::NoteOff {
                        key: 60,
                        velocity: 0,
                    },
                });
            }
            let frames = if block % 3 == 0 { 64 } else { 128 };
            let ticket = Ticket {
                instrument: 0,
                generation,
                start,
                frames,
            };
            let mut out = vec![[0.0; 2]; frames as usize];
            host.cycle(ticket, &events, &mut out).unwrap();
            for value in out.iter().flatten() {
                peaks[block / 10] = peaks[block / 10].max(value.abs());
            }
            start += u64::from(frames);
            std::thread::sleep(Duration::from_millis(8));
        }
        drop(worker.stdin.take());
        assert!(worker.wait().unwrap().success());
        assert!(
            peaks[0] > 1e-5 && peaks[1] == 0.0 && peaks[2] > 1e-5,
            "{peaks:?}"
        );
    }
}
