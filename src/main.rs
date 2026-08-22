#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "midi")]
mod midi;

fn run(args: &[String]) -> Result<(), String> {
    match args {
        _ if args.is_empty() || matches!(args, [arg] if arg == "--help" || arg == "-h") => {
            println!("Rindra · Engine preview");
            println!("  cargo run --example first_session   Trace two simulated keyboards");
            #[cfg(feature = "midi")]
            {
                println!("  rindra inputs                      List MIDI inputs");
                println!("  rindra monitor <ID> [ID ...]       Show keys and pedal without audio");
            }
            #[cfg(feature = "audio")]
            {
                println!("  rindra outputs                     List available audio outputs");
                println!("  rindra check <ID> [--frames N] [--tone]");
                println!(
                    "      Run a two-second silent stereo check. Add --tone for a quiet left/right test."
                );
            }
            #[cfg(not(feature = "audio"))]
            println!("  cargo run --features audio -- outputs   List audio outputs");
            Ok(())
        }
        #[cfg(feature = "midi")]
        [cmd] if cmd == "inputs" => midi::list(),
        #[cfg(feature = "midi")]
        [cmd, ids @ ..] if cmd == "monitor" => midi::monitor(ids),
        #[cfg(not(feature = "midi"))]
        [cmd, ..] if cmd == "inputs" || cmd == "monitor" => {
            Err("MIDI support is disabled. Build with --features midi.".into())
        }
        #[cfg(feature = "audio")]
        [cmd] if cmd == "outputs" => audio::list(),
        #[cfg(feature = "audio")]
        [cmd, id, options @ ..] if cmd == "check" => audio::check(id, options),
        #[cfg(feature = "audio")]
        [cmd] if cmd == "check" => Err("Choose an output ID from rindra outputs.".into()),
        #[cfg(not(feature = "audio"))]
        [cmd, ..] if cmd == "outputs" || cmd == "check" => {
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
