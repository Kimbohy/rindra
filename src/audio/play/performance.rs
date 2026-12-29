//! Exercise real plugin failures only on a private virtual audio device.
use crate::midi::virtual_ports::keyboard;
use rindra_core::Transpose;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
#[ignore = "requires scripts/check-pipewire.sh --vst3 and a sustaining test synth"]
fn private_vst3_performance() {
    use super::sustain::{Entry, PedalSource, Sustain};
    let binary = std::env::var("RINDRA_TEST_PLAYER").unwrap();
    let vst = std::env::var("RINDRA_TEST_SYNTH").unwrap();
    let frames = std::env::var("RINDRA_TEST_VST3_FRAMES").unwrap();
    let (a, mut first) = keyboard("sustain");
    let (b, mut second) = keyboard("fault");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Rehearsal rack.rindra");
    let mut original = Command::new(&binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            "--frames",
            &frames,
            "--vst3",
            &vst,
            "--gain",
            "-18",
            "--main-fader",
            "2",
            "1",
            "21",
            "-30",
            "-6",
            "--keys",
            "60",
            "64",
            "--velocity",
            "80",
            "127",
            "--velocity-ramp",
            "110",
            "--vst3",
            &vst,
            "--input",
            "2",
            "--pedal",
            "1",
            "--pedal-entry",
            "next",
            "--keys",
            "72",
            "127",
            "--layer-transpose",
            "-5",
            "--velocity-curve",
            "fixed",
            "110",
            "--gain",
            "-24",
            "--vst3",
            &vst,
            "--input",
            "2",
            "--pedal",
            "off",
            "--keys",
            "0",
            "72",
            "--layer-transpose",
            "off",
            "--velocity-curve",
            "hard",
            "--gain",
            "-24",
            "--bus",
            "group",
            "upper",
            "--send",
            "2",
            "main",
            "off",
            "--send",
            "2",
            "upper",
            "-60",
            "--send",
            "upper",
            "main",
            "0",
            "--master",
            "upper",
            "mute",
            "--mix",
            "monitor",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut console = original.stdin.take().unwrap();
    let mut output = BufReader::new(original.stdout.take().unwrap()).lines();
    for line in output.by_ref() {
        if line.unwrap().starts_with("VST3 instruments") {
            break;
        }
    }
    writeln!(console, "transpose 12").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // The replacement can be heard on Main only if the edited group path
    // survives save/reopen. Choosing Monitor must remain local to this launch.
    writeln!(console, "send 2 upper -18").unwrap();
    writeln!(console, "master upper -6").unwrap();
    writeln!(console, "master upper unmute").unwrap();
    writeln!(console, "master monitor mute").unwrap();
    writeln!(console, "save {}", path.display()).unwrap();
    assert!(output.any(|line| line.unwrap().starts_with("Saved rack")));
    writeln!(console, "quit").unwrap();
    assert!(original.wait().unwrap().success());
    let (layers, mix) = super::rack::load(&path).unwrap();
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[0].keys, [60, 64]);
    assert_eq!(layers[1].keys, [72, 127]);
    assert_eq!(layers[2].keys, [0, 72]);
    assert_eq!(layers[0].transpose, Transpose::Global);
    assert_eq!(layers[1].transpose, Transpose::Custom(-5));
    assert_eq!(layers[2].transpose, Transpose::Off);
    assert_eq!(layers[0].velocity, [80, 127]);
    assert_eq!(layers[0].mapping().map(90), Some(37));
    assert_eq!(layers[1].mapping().map(1), Some(110));
    assert_eq!(layers[2].mapping().map(118), Some(110));
    assert_eq!(layers[1].input, 1);
    assert_eq!(layers[0].sustain, Sustain::default());
    assert_eq!(layers[1].sustain.source, PedalSource::Input(0));
    assert_eq!(layers[1].sustain.entry, Entry::Next);
    assert_eq!(layers[2].sustain.source, PedalSource::Off);
    use super::mix::{MainFader, Setup};
    assert_eq!(
        layers[0].main_fader,
        MainFader::Pickup {
            input: 1,
            channel: 1,
            cc: 21,
            from_db: -30.0,
            to_db: -6.0,
        }
    );
    let mut expected = super::mix::Mix::stereo([-18.0, -24.0, -24.0]);
    for edit in [
        Setup::Bus("group", "upper"),
        Setup::Send("2", "main", "off"),
        Setup::Send("2", "upper", "-18"),
        Setup::Send("upper", "main", "0"),
        Setup::Master("upper", "-6"),
        Setup::Master("monitor", "mute"),
    ] {
        expected.configure(edit).unwrap();
    }
    assert_eq!(mix, expected);

    let mut child = Command::new(binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            "--frames",
            &frames,
            "--rack",
        ])
        .arg(&path)
        .args(["--plugins", &vst])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut console = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut workers = vec![];
    loop {
        let line = lines.next().expect("Player exited during startup").unwrap();
        println!("{line}");
        if line.starts_with("Instrument ") {
            let pid = line
                .split(" · worker ")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap();
            workers.push(pid.parse::<u32>().unwrap());
        }
        if line.starts_with("VST3 instruments") {
            break;
        }
    }
    assert_eq!(workers.len(), 3);
    let signal = |pid: u32, flag: &str| {
        // Only target workers currently owned by this test's player process.
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        assert!(
            status
                .lines()
                .any(|l| l == format!("PPid:\t{}", child.id()))
        );
        assert!(
            Command::new("kill")
                .arg(flag)
                .arg(pid.to_string())
                .status()
                .unwrap()
                .success()
        );
    };
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    pause(250);
    first.send(&[0x90, 59, 110]).unwrap(); // below the saved key range
    pause(200);
    first.send(&[0x80, 59, 0]).unwrap();
    first.send(&[0x90, 60, 50]).unwrap(); // filtered by velocity
    pause(200);
    first.send(&[0x80, 60, 0]).unwrap();
    pause(100);
    let start = std::time::Instant::now();
    first.send(&[0x90, 60, 110]).unwrap();
    first.send(&[0xb0, 64, 127]).unwrap(); // Keep down through worker loss and retry.
    // Hold C4 across a global change. The shared physical C5 should still
    // play G4 on the fixed layer and C5 on the bypassed layer.
    pause(150);
    writeln!(console, "transpose 5").unwrap();
    pause(150);
    // At the shared boundary, Fixed and Hard both send 110 for this strike.
    second.send(&[0x90, 72, 118]).unwrap();
    pause(300);
    signal(workers[1], "-STOP");
    pause(300);
    signal(workers[2], "-KILL");
    pause(350);
    writeln!(console, "retry 2").unwrap();
    assert!(lines.by_ref().any(|line| {
        let line = line.unwrap();
        println!("{line}");
        line.starts_with("Instrument 2 rejoined")
    }));
    pause(250);
    second.send(&[0x80, 72, 0]).unwrap();
    first.send(&[0xb0, 64, 100]).unwrap(); // Repeated down is not a new press.
    // Only layer 3 used to play 71. Retrying layer 2 must not widen its range.
    second.send(&[0x90, 71, 110]).unwrap();
    pause(250);
    second.send(&[0x80, 71, 0]).unwrap();
    let attack = start.elapsed().as_millis();
    second.send(&[0x90, 72, 1]).unwrap(); // Fixed still sends 110 after retry
    pause(350);
    writeln!(console, "panic").unwrap();
    std::fs::write(
        std::env::var("RINDRA_TEST_MARKER").unwrap(),
        attack.to_string(),
    )
    .unwrap();
    pause(300);
    first.send(&[0x90, 64, 90]).unwrap(); // global +5 plays A4 at velocity 37
    pause(350);
    first.send(&[0x80, 64, 0]).unwrap();
    pause(350);
    // The recovered layer should ignore its own keyboard's pedal.
    first.send(&[0xb0, 64, 0]).unwrap();
    second.send(&[0xb0, 64, 127]).unwrap();
    second.send(&[0x90, 72, 90]).unwrap();
    pause(150);
    second.send(&[0x80, 72, 0]).unwrap();
    pause(450);
    second.send(&[0xb0, 64, 0]).unwrap();
    // Repeat with the shared pedal, then play once more after lifting it.
    first.send(&[0xb0, 64, 127]).unwrap();
    pause(75);
    second.send(&[0x90, 72, 90]).unwrap();
    pause(150);
    second.send(&[0x80, 72, 0]).unwrap();
    pause(450);
    first.send(&[0xb0, 64, 0]).unwrap();
    pause(1100);
    second.send(&[0x90, 72, 90]).unwrap();
    pause(150);
    second.send(&[0x80, 72, 0]).unwrap();
    pause(450);
    // A sweep on the note keyboard must leave the assigned control alone.
    // Input 2 crosses the marker (64) without landing on it. Compare equal
    // attacks before contact, at contact, at both ends and after a manual edit.
    for position in [0, 64, 127] {
        first.send(&[0xb0, 21, position]).unwrap();
    }
    for position in [106, 40, 0, 127, 110] {
        if position == 110 {
            writeln!(console, "send 1 main -18").unwrap();
            assert!(
                lines
                    .by_ref()
                    .any(|line| line.unwrap() == "1 → main · -18 dB")
            );
        }
        second.send(&[0xb0, 21, position]).unwrap();
        pause(75);
        first.send(&[0x90, 64, 90]).unwrap();
        pause(250);
        first.send(&[0x80, 64, 0]).unwrap();
        pause(75);
    }
    writeln!(console, "quit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(child.wait().unwrap().success());
}
