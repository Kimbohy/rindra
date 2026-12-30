#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "midi")]
mod midi;
mod plugins;

fn run(args: &[String]) -> Result<(), String> {
    match args {
        _ if args.is_empty() || matches!(args, [arg] if arg == "--help" || arg == "-h") => {
            println!("Rindra · Engine preview");
            println!("  rindra probe <BUNDLE> [CLASS_ID]   Test one VST3 offline without speakers");
            println!("  rindra scan [PATH ...]             Find native VST3 classes in isolated workers");
            println!("  cargo run --example first_session   Trace two simulated keyboards");
            #[cfg(all(feature = "audio", feature = "midi"))]
            {
                println!("  rindra play OUTPUT INPUT [INPUT ...] [--frames N] [--vst3 BUNDLE ...]");
                println!("  rindra play OUTPUT INPUT [INPUT ...] --rack FILE.rindra [--plugins PATH ...]");
                println!("      Default · main on pair 1. Use --mix NAME for another mix on pair 1.");
                println!("      Or repeat --pair N MIX for explicit assignments, e.g. --pair 1 main --pair 2 monitor.");
                println!("      Pair 1 uses channels 1–2, pair 2 uses 3–4. Unassigned channels are silent.");
                println!("      Setup · --bus group|monitor|output NAME  --send SOURCE BUS DB|mute|unmute|off");
                println!("      Optional console · --return AUDIO_ID [--return-pair N] --send return monitor DB");
                println!("      Assign that monitor to an output. Use retry return after input loss.");
                println!("      Repeat --scene N[,N...] to select instruments, e.g. --scene 1,3 --scene 2,3.");
                println!("      Momentary buttons · repeat --scene-cc INPUT CHANNEL CC next|previous|N.");
                println!("      Panic · repeat --panic-cc INPUT CHANNEL CC. CC64 stays reserved for sustain.");
                println!("      Use --scene-cc off or --panic-cc off to clear that type of saved button.");
                println!("      Set --start-transpose N (−48 to 48) or --scene-setting N SETTING VALUE.");
                println!("      Settings · start global|N  remember-main on|off  remember-transpose on|off");
                println!("      Edit during playback with scene N SETTING VALUE.");
                println!("      Live · scenes lists selections. Use scene N to switch on the next block.");
                println!("      Live · meters shows recent MIDI, instrument and stereo output levels.");
                println!("      Live · status prints one read-only JSON snapshot of the session.");
                #[cfg(target_os = "linux")]
                println!("      --inspect shares status locally with rindra-mcp. Type inspect off to revoke.");
                println!("      Live · mix  send SOURCE BUS DB|mute|unmute  master BUS DB|mute|unmute");
                println!("      Set initial masters with --master BUS DB|mute|unmute.");
                println!("      Save a new rack during playback with save FILE.rindra.");
                println!("      With no plugins, play the sine instrument. Repeat --vst3 for layers.");
                println!("      Per layer · --class ID  --preset FILE.vstpreset  --input N  --gain DB");
                println!("      Inclusive ranges · --keys MIN MAX (0–127 before transpose)  --velocity MIN MAX (1–127)");
                println!("      Per layer · --velocity-curve linear|soft|hard|fixed N (default linear, fixed N from 1 to 127)");
                println!("      Gradual entry · --velocity-ramp END (1 < MIN < END ≤ MAX, except fixed)");
                println!("      Per layer · --layer-transpose global|off|N (default global, fixed N from −48 to 48)");
                println!("      Sustain · --pedal own|off|N (default own, N selects another input on the same channel)");
                println!("      On entry · --pedal-entry immediate|next (default immediate, next waits for a fresh press)");
                println!("      Per layer · --main-fader INPUT CHANNEL CC FROM_DB TO_DB (absolute MIDI with Pickup)");
                println!("      Channel 1–16 · CC 0–119 except 64 · distinct endpoints −60 to 0 dB · type mix for markers");
                println!("      With a VST3 rack, --controller N opens one extra input at the end for MIDI Learn.");
                println!("      MIDI Learn · learn N [FROM_DB TO_DB] for instrument N → Main, then move a fader.");
                println!("      Or learn scene next|previous|N or learn panic, then press a momentary button.");
                println!("      Use learn confirm to assign, learn replace to remove existing links, or learn cancel.");
                println!("      Live · transpose N temporarily shifts layers that follow global transpose.");
            }
            #[cfg(feature = "midi")]
            {
                println!("  rindra inputs                      List MIDI inputs");
                println!("  rindra monitor <ID> [ID ...]       Show keys and pedal without audio");
            }
            #[cfg(feature = "audio")]
            {
                println!("  rindra audio-inputs                List console return inputs");
                println!("  rindra outputs                     List available audio outputs");
                println!("  rindra check <ID> [--frames N] [--tone] [--pair N]");
                println!(
                    "      Run a two-second silent check. Add --tone for a quiet left/right test on pair N (default 1)."
                );
            }
            #[cfg(not(feature = "audio"))]
            println!("  cargo run --features audio -- outputs   List audio outputs");
            Ok(())
        }
        [cmd, args @ ..] if cmd == "probe" => plugins::probe(args),
        [cmd, paths @ ..] if cmd == "scan" => plugins::scan(paths),
        #[cfg(all(feature = "audio", feature = "midi"))]
        [cmd, id, args @ ..] if cmd == "play" => audio::play(id, args),
        [cmd, ..] if cmd == "play" => Err("Build with --features audio,midi and use rindra play OUTPUT INPUT [INPUT ...] [--frames N].".into()),
        #[cfg(feature = "midi")]
        [cmd] if cmd == "inputs" => midi::list(),
        #[cfg(feature = "midi")]
        [cmd, ids @ ..] if cmd == "monitor" => midi::monitor(ids),
        #[cfg(not(feature = "midi"))]
        [cmd, ..] if cmd == "inputs" || cmd == "monitor" => {
            Err("MIDI support is disabled. Build with --features midi.".into())
        }
        #[cfg(feature = "audio")]
        [cmd] if cmd == "outputs" => audio::list(audio::Direction::Playback),
        #[cfg(feature = "audio")]
        [cmd] if cmd == "audio-inputs" => audio::list(audio::Direction::Capture),
        #[cfg(feature = "audio")]
        [cmd, id, options @ ..] if cmd == "check" => audio::check(id, options),
        #[cfg(feature = "audio")]
        [cmd] if cmd == "check" => Err("Choose an output ID from rindra outputs.".into()),
        #[cfg(not(feature = "audio"))]
        [cmd, ..] if matches!(cmd.as_str(), "outputs" | "audio-inputs" | "check") => {
            Err("Audio support is disabled. Build with --features audio.".into())
        }
        _ => Err("Unknown command or arguments. Run rindra --help.".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("Rindra · {message}");
            ExitCode::FAILURE
        }
    }
}
