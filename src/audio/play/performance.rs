//! Exercise real plugin failures only on a private virtual audio device.
use crate::midi::virtual_ports::keyboard;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
#[ignore = "requires scripts/check-pipewire.sh --vst3 and a sustaining test synth"]
fn private_vst3_performance() {
    let binary = std::env::var("RINDRA_TEST_PLAYER").unwrap();
    let vst = std::env::var("RINDRA_TEST_SYNTH").unwrap();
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
            "128",
            "--vst3",
            &vst,
            "--gain",
            "-18",
            "--velocity",
            "80",
            "127",
            "--vst3",
            &vst,
            "--input",
            "2",
            "--gain",
            "-24",
            "--vst3",
            &vst,
            "--input",
            "2",
            "--gain",
            "-24",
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
    writeln!(console, "save {}", path.display()).unwrap();
    assert!(output.any(|line| line.unwrap().starts_with("Saved rack")));
    writeln!(console, "quit").unwrap();
    assert!(original.wait().unwrap().success());
    let (layers, mix) = super::rack::load(&path).unwrap();
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[0].velocity, [80, 127]);
    assert_eq!(layers[1].input, 1);
    assert_eq!(mix, super::mix::Mix::stereo([-18.0, -24.0, -24.0]));

    let mut child = Command::new(binary)
        .args(["play", "pipewire:rindra-test-sink", &a, &b, "--rack"])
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
    first.send(&[0x90, 60, 50]).unwrap(); // filtered by velocity
    pause(200);
    first.send(&[0x80, 60, 0]).unwrap();
    pause(100);
    let start = std::time::Instant::now();
    first.send(&[0x90, 60, 110]).unwrap();
    pause(300);
    second.send(&[0x90, 72, 110]).unwrap();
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
    let attack = start.elapsed().as_millis();
    second.send(&[0x90, 72, 110]).unwrap();
    pause(350);
    writeln!(console, "panic").unwrap();
    std::fs::write(
        std::env::var("RINDRA_TEST_MARKER").unwrap(),
        attack.to_string(),
    )
    .unwrap();
    pause(300);
    first.send(&[0x90, 64, 110]).unwrap();
    pause(350);
    first.send(&[0x80, 64, 0]).unwrap();
    pause(250);
    writeln!(console, "quit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(child.wait().unwrap().success());
}
