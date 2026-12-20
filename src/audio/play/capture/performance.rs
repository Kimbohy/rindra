//! Run only on the isolated PipeWire server provisioned by check-pipewire.sh.
use crate::midi::virtual_ports::keyboard;
use std::io::{BufRead, BufReader, Seek, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Source(Child);

impl Source {
    fn start(name: &str, left: f32, right: f32) -> Self {
        // Pair 1 carries a decoy. Only pair 2 should ever reach Monitor.
        let mut file = tempfile::tempfile().unwrap();
        let mut period = Vec::new();
        for n in 0..1200 {
            for hz in [3600.0, 3600.0, left, right] {
                let x = (std::f32::consts::TAU * n as f32 * hz / 48000.0).sin();
                period.extend((0.04 * x).to_ne_bytes());
            }
        }
        for _ in 0..400 {
            file.write_all(&period).unwrap();
        }
        file.rewind().unwrap();
        let props = format!(
            "{{ media.class=Audio/Source node.name={name} node.description={name} audio.channels=4 audio.position=[ FL FR RL RR ] }}"
        );
        let child = Command::new("pw-play")
            .args([
                "--raw",
                "--rate",
                "48000",
                "--format",
                "f32",
                "--channels",
                "4",
                "--channel-map",
                "FL,FR,RL,RR",
                "--target",
                "0",
                "--properties",
                &props,
                "-",
            ])
            .stdin(file)
            .spawn()
            .unwrap();
        let source = Self(child);
        for _ in 0..50 {
            let ports = Command::new("pw-link").arg("-o").output().unwrap();
            if String::from_utf8_lossy(&ports.stdout).contains(&format!("{name}:capture_RR")) {
                return source;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Missing virtual console {name}");
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "only run through scripts/check-pipewire.sh --return"]
fn private_console_return() {
    let binary = std::env::var("RINDRA_TEST_PLAYER").unwrap();
    let frames = std::env::var("RINDRA_TEST_RETURN_FRAMES").unwrap();
    let _spare = Source::start("rindra-unused", 3600., 3600.);
    let console = Source::start("rindra-console", 1200., 1600.);
    let list = Command::new(&binary).arg("audio-inputs").output().unwrap();
    let names = String::from_utf8(list.stdout).unwrap();
    assert!(names.contains("pipewire:rindra-console"));
    assert!(!names.contains("pipewire:rindra-test-sink"));
    let (id, mut keys) = keyboard("return");
    let mut player = Command::new(binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &id,
            "--frames",
            &frames,
            "--pair",
            "1",
            "main",
            "--pair",
            "2",
            "monitor",
            "--return",
            "pipewire:rindra-console",
            "--return-pair",
            "2",
            "--send",
            "return",
            "monitor",
            "-6.0206",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut commands = player.stdin.take().unwrap();
    let mut lines = BufReader::new(player.stdout.take().unwrap()).lines();
    let mut wait_for = |expected: &str| {
        for line in lines.by_ref() {
            let line = line.unwrap();
            println!("{line}");
            if line.contains(expected) {
                return;
            }
        }
        panic!("Missing player message: {expected}");
    };
    let pause = || std::thread::sleep(Duration::from_millis(350));
    let ready = "Console return · pipewire:rindra-console · pair 2";
    wait_for(ready);
    pause();
    keys.send(&[0x90, 69, 127]).unwrap();
    pause();
    for cmd in [
        "send return monitor mute",
        "send return monitor unmute",
        "panic",
    ] {
        writeln!(commands, "{cmd}").unwrap();
        pause();
    }
    keys.send(&[0x90, 69, 127]).unwrap();
    pause();
    writeln!(commands, "mix").unwrap();
    wait_for(ready);
    drop(console);
    std::thread::sleep(Duration::from_millis(900));
    writeln!(commands, "mix").unwrap();
    wait_for("Console return · pipewire:rindra-console · offline");
    let _replacement = Source::start("rindra-console", 1800., 2200.);
    // Reappearance alone must not restore the return.
    writeln!(commands, "panic").unwrap();
    pause();
    keys.send(&[0x90, 69, 127]).unwrap();
    pause();
    writeln!(commands, "retry return").unwrap();
    wait_for(ready);
    pause();
    writeln!(commands, "panic").unwrap();
    pause();
    writeln!(commands, "master monitor mute").unwrap();
    pause();
    writeln!(commands, "mix\nquit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(player.wait().unwrap().success());
}
