//! Exercise real plugin failures only on a private virtual audio device.
use crate::midi::virtual_ports::keyboard;
use rindra_core::Transpose;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

fn wait_for(lines: &mut impl Iterator<Item = std::io::Result<String>>, prefix: &str) {
    for line in lines {
        let line = line.unwrap();
        println!("{line}");
        if line.starts_with(prefix) {
            return;
        }
    }
    panic!("Player exited before {prefix}");
}

#[test]
#[ignore = "requires scripts/check-pipewire.sh --vst3 and a sustaining test synth"]
fn private_vst3_performance() {
    use super::sustain::{Entry, PedalSource, Sustain};
    let binary = std::env::var("RINDRA_TEST_PLAYER").unwrap();
    let vst = std::env::var("RINDRA_TEST_SYNTH").unwrap();
    let frames = std::env::var("RINDRA_TEST_VST3_FRAMES").unwrap();
    let (a, mut first) = keyboard("sustain");
    let (b, mut second) = keyboard("fault");
    let (pedal, mut buttons) = keyboard("scenes");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Rehearsal rack.rindra");
    let mut original = Command::new(&binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            &pedal,
            "--frames",
            &frames,
            "--scene",
            "1,2,3",
            "--scene",
            "2,3",
            "--scene",
            "1,2",
            "--scene",
            "3",
            "--controller",
            "3",
            "--start-transpose",
            "-2",
            "--scene-setting",
            "1",
            "remember-transpose",
            "on",
            "--scene-setting",
            "3",
            "start",
            "0",
            "--vst3",
            &vst,
            "--gain",
            "-18",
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
    wait_for(&mut output, "VST3 instruments");
    // Learn the spare controller from scratch. Remap the last button while
    // playing scene 1. Neither its old nor its new action may fire on review.
    for (cc, target, action) in [
        (80, "scene next", "next"),
        (81, "scene previous", "previous"),
        (82, "scene 2", "scene 2"),
        (82, "scene 3", "scene 3"),
        (83, "panic", "Panic"),
    ] {
        writeln!(console, "learn {target}").unwrap();
        wait_for(&mut output, &format!("MIDI Learn armed · {action}"));
        buttons.send(&[0xbf, cc, 64]).unwrap();
        let proposed = format!("input 3 · Ch 16 · CC {cc} → {action}");
        let command = if target == "scene 3" {
            wait_for(&mut output, "Existing scene button · scene 2");
            "replace"
        } else {
            "confirm"
        };
        let kind = if target == "panic" { "Panic" } else { "scene" };
        wait_for(&mut output, &format!("Proposed {kind} button · {proposed}"));
        writeln!(console, "learn {command}").unwrap();
        wait_for(&mut output, &format!("MIDI Learn assigned · {proposed}"));
        buttons.send(&[0xbf, cc, 127]).unwrap(); // held across confirmation
        buttons.send(&[0xbf, cc, 0]).unwrap();
    }
    writeln!(console, "scenes").unwrap();
    wait_for(&mut output, "Scene 1 · instruments 1,2,3 · selected");
    // Discover an unassigned control, then save while a second assignment
    // to the same control is still awaiting confirmation.
    writeln!(console, "learn 1 -30 -6").unwrap();
    wait_for(&mut output, "MIDI Learn armed · 1");
    second.send(&[0xb0, 21, 64]).unwrap();
    wait_for(
        &mut output,
        "MIDI Learn detected · input 2 · Ch 1 · CC 21 · position 64",
    );
    writeln!(console, "learn confirm").unwrap();
    wait_for(
        &mut output,
        "MIDI Learn assigned · input 2 · Ch 1 · CC 21 → instrument 1 main",
    );
    writeln!(console, "learn 3 -6 -30").unwrap();
    wait_for(&mut output, "MIDI Learn armed · 3");
    second.send(&[0xb0, 21, 127]).unwrap();
    wait_for(&mut output, "Existing assignments for this control");
    wait_for(&mut output, "  1 → main · -30 to -6 dB");
    wait_for(&mut output, "Proposed · 3 → main");
    writeln!(console, "scene 3 remember-main off").unwrap();
    wait_for(
        &mut output,
        "Scene 3 · instruments 1,2 · start 0 · remember-main off",
    );
    writeln!(console, "transpose 12").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // The replacement can be heard on Main only if the edited group path
    // survives save/reopen. Choosing Monitor must remain local to this launch.
    writeln!(console, "send 2 upper -18").unwrap();
    writeln!(console, "master upper -6").unwrap();
    writeln!(console, "master upper unmute").unwrap();
    writeln!(console, "master monitor mute").unwrap();
    writeln!(console, "save {}", path.display()).unwrap();
    wait_for(&mut output, "Saved rack");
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
    use super::mix::{MainFader, SceneButton, Setup};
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
    assert_eq!(layers[2].main_fader, MainFader::Off);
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
    expected
        .define_scenes(&["1,2,3", "2,3", "1,2", "3"], 3)
        .unwrap();
    expected.set_global_start("-2").unwrap();
    expected.set_scene("1", "remember-transpose", "on").unwrap();
    expected.set_scene("3", "start", "0").unwrap();
    expected.set_scene("3", "remember-main", "off").unwrap();
    expected.set_buttons(vec![
        SceneButton::parse(2, "16", "80", "next").unwrap(),
        SceneButton::parse(2, "16", "81", "previous").unwrap(),
        SceneButton::parse(2, "16", "82", "3").unwrap(),
    ]);
    expected.set_panic_buttons(vec![crate::midi::Source::parse(2, "16", "83").unwrap()]);
    assert_eq!(mix, expected);

    let mut child = Command::new(binary)
        .args([
            "play",
            "pipewire:rindra-test-sink",
            &a,
            &b,
            &pedal,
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
    // The saved start of −2 makes physical D4 sound C4, even though the
    // original player was at +12 when it saved with transpose recall on.
    first.send(&[0x90, 62, 110]).unwrap();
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
    let failed = super::tests::read_meters(&mut console, &mut lines, "main");
    assert!(failed.contains("Instrument 1 · input 1 · L "));
    assert!(failed.contains("Instrument 2 · input 2 · offline"));
    assert!(failed.contains("Instrument 3 · input 2 · offline"));
    writeln!(console, "retry 2").unwrap();
    wait_for(&mut lines, "Instrument 2 rejoined");
    pause(250);
    let rejoined = super::tests::read_meters(&mut console, &mut lines, "main");
    assert!(rejoined.contains("Instrument 2 · input 2 · silent"));
    assert!(rejoined.contains("Instrument 3 · input 2 · offline"));
    second.send(&[0x80, 72, 0]).unwrap();
    first.send(&[0xb0, 64, 100]).unwrap(); // Repeated down is not a new press.
    // Only layer 3 used to play 71. Retrying layer 2 must not widen its range.
    second.send(&[0x90, 71, 110]).unwrap();
    pause(250);
    second.send(&[0x80, 71, 0]).unwrap();
    let attack = start.elapsed().as_millis();
    second.send(&[0x90, 72, 1]).unwrap(); // Fixed still sends 110 after retry
    pause(350);
    // The saved Panic button must silence both the surviving and retried
    // worker while the third is offline. Hold it through the next attack.
    buttons.send(&[0xbf, 83, 127]).unwrap();
    pause(300);
    first.send(&[0x90, 64, 90]).unwrap(); // global +5 plays A4 at velocity 37
    pause(50);
    buttons.send(&[0xbf, 83, 64]).unwrap(); // repeated down must leave A4 sounding
    pause(300);
    buttons.send(&[0xbf, 83, 0]).unwrap();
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
    let mut strike = || {
        pause(75);
        first.send(&[0x90, 64, 90]).unwrap();
        pause(250);
        first.send(&[0x80, 64, 0]).unwrap();
        pause(75);
    };
    for position in [106, 40, 0, 127, 110] {
        if position == 110 {
            writeln!(console, "send 1 main -18").unwrap();
            wait_for(&mut lines, "1 → main · -18 dB");
        }
        second.send(&[0xb0, 21, position]).unwrap();
        strike();
    }

    // At 110 the marker is 64. A live sweep would end at −6 dB. Compare
    // identical attacks during review, after cancel and after fresh Pickup.
    writeln!(console, "learn 3 -6 -30").unwrap();
    wait_for(&mut lines, "MIDI Learn armed · 3");
    for position in [64, 0, 127] {
        second.send(&[0xb0, 21, position]).unwrap();
    }
    wait_for(&mut lines, "Proposed · 3 → main");
    strike();
    writeln!(console, "learn cancel").unwrap();
    wait_for(&mut lines, "MIDI Learn cancelled");
    second.send(&[0xb0, 21, 100]).unwrap();
    strike();
    for position in [64, 0] {
        second.send(&[0xb0, 21, position]).unwrap();
    }
    strike();

    // The departing layer keeps its held F4 (+5). A second C4 should be
    // silent while scene 2 has only the recovered instrument available.
    writeln!(console, "send 1 main -18").unwrap();
    wait_for(&mut lines, "1 → main · -18 dB");
    writeln!(console, "learn 1").unwrap();
    wait_for(&mut lines, "MIDI Learn armed · 1");
    let departing = start.elapsed().as_millis();
    first.send(&[0x90, 60, 110]).unwrap();
    pause(250);
    buttons.send(&[0xbf, 80, 64]).unwrap();
    buttons.send(&[0xbf, 80, 127]).unwrap(); // still down
    wait_for(&mut lines, "MIDI Learn cancelled on scene change");
    wait_for(&mut lines, "Scene 2 selected · 1 of 2 active");
    pause(350);
    first.send(&[0x80, 60, 0]).unwrap();
    pause(300);
    first.send(&[0x90, 60, 110]).unwrap();
    pause(300);
    first.send(&[0x80, 60, 0]).unwrap();
    pause(100);
    writeln!(console, "scenes").unwrap();
    wait_for(&mut lines, "Scene 2 · instruments 2,3 · selected");

    // Keep the shared worker sounding G4 through the next switch. Queue a
    // listing behind an unavailable scene and check which one stayed active.
    let shared = start.elapsed().as_millis();
    second.send(&[0x90, 72, 110]).unwrap();
    pause(250);
    for value in [63, 127, 0] {
        buttons.send(&[0xbf, 80, value]).unwrap();
    }
    wait_for(&mut lines, "Scene 3 selected · 2 of 2 active");
    pause(350);
    second.send(&[0x80, 72, 0]).unwrap();
    writeln!(console, "scene 4").unwrap();
    writeln!(console, "scenes").unwrap();
    wait_for(&mut lines, "Scene 3 · instruments 1,2 · selected");
    pause(300);
    let mut strike_c4 = || {
        let onset = start.elapsed().as_millis();
        first.send(&[0x90, 60, 110]).unwrap();
        pause(350);
        first.send(&[0x80, 60, 0]).unwrap();
        pause(250);
        onset
    };
    let returning = strike_c4();
    // Scene 3 discards both live edits. Scene 1 remembers the +5 it had
    // when the held F4 departed, even though its configured start is −2.
    writeln!(console, "send 1 main -30").unwrap();
    wait_for(&mut lines, "1 → main · -30 dB");
    pause(75);
    let quiet = strike_c4();
    writeln!(console, "transpose 7").unwrap();
    writeln!(console, "scenes").unwrap();
    wait_for(&mut lines, "Scene 3 · instruments 1,2 · selected");
    // Two quick Previous presses must visit scene 2 on the way to 1.
    for value in [127, 0, 64, 127, 0] {
        buttons.send(&[0xbf, 81, value]).unwrap();
    }
    wait_for(
        &mut lines,
        "Scene 2 selected · 1 of 2 active · transpose -2",
    );
    wait_for(&mut lines, "Scene 1 selected · 2 of 3 active · transpose 5");
    let remembered = strike_c4();
    buttons.send(&[0xbf, 82, 127]).unwrap();
    buttons.send(&[0xbf, 82, 0]).unwrap();
    wait_for(&mut lines, "Scene 3 selected · 2 of 2 active · transpose 0");
    let restored = strike_c4();
    std::fs::write(
        std::env::var("RINDRA_TEST_MARKER").unwrap(),
        format!("{attack} {departing} {shared} {returning} {quiet} {remembered} {restored}"),
    )
    .unwrap();
    writeln!(console, "quit").unwrap();
    for line in lines {
        println!("{}", line.unwrap());
    }
    assert!(child.wait().unwrap().success());
}
