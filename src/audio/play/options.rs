use super::capture::Request;
use super::mix::{MainFader, MidiControls, Mix, Routing, SceneButton, Setup};
use super::response::Response;
use super::sustain::{Entry, PedalSource, Sustain};
use crate::audio::stream::Pair;
use crate::plugins::live::Plugin;
use rindra_core::{Curve, Transpose, Velocity};
use std::path::PathBuf;

pub(super) struct Options<'a> {
    pub ids: &'a [String],
    #[cfg(target_os = "linux")]
    pub inspect: bool,
    pub frames: Option<u32>,
    pub capture: Option<Request>,
    pub layers: Vec<Spec>,
    pub roots: Vec<PathBuf>,
    pub mix: Mix,
    pub routing: Routing,
    pub midi_controls: MidiControls,
}

#[derive(Clone)]
pub(super) struct Spec {
    pub plugin: Plugin,
    pub input: usize,
    pub keys: [u8; 2],
    pub velocity: [u8; 2],
    pub response: Response,
    pub transpose: Transpose,
    pub sustain: Sustain,
    pub main_fader: MainFader,
}

pub(super) fn semitones(text: &str) -> Option<i8> {
    text.parse().ok().filter(|n| (-48..=48).contains(n))
}

fn velocity_curve(name: &str, rest: &mut &[String]) -> Result<Curve, &'static str> {
    match name {
        "linear" => Ok(Curve::Linear),
        "soft" => Ok(Curve::Soft),
        "hard" => Ok(Curve::Hard),
        "fixed" => {
            let level = rest
                .split_off_first()
                .ok_or("Use --velocity-curve fixed N.")?;
            level
                .parse()
                .map(Curve::Fixed)
                .map_err(|_| "Expected a fixed velocity from 1 to 127.")
        }
        _ => Err("Choose linear, soft, hard or fixed N for --velocity-curve."),
    }
}

impl Spec {
    pub const ALL_KEYS: [u8; 2] = [0, 127];

    // Include dedicated controllers in the input order on reopen.
    pub fn input_count(
        layers: &[Self],
        buttons: impl Iterator<Item = crate::midi::Source>,
    ) -> Result<usize, &'static str> {
        let mut used = [false; crate::midi::MAX_INPUTS];
        for source in buttons {
            *used
                .get_mut(source.input)
                .ok_or("Button input is out of range.")? = true;
        }
        for layer in layers {
            let pedal = layer.sustain.input(layer.input);
            if pedal.is_none() && layer.sustain.entry == Entry::Next {
                return Err("Cannot wait for a pedal press when the pedal is off.");
            }
            for input in [Some(layer.input), pedal, layer.main_fader.input()]
                .into_iter()
                .flatten()
            {
                *used.get_mut(input).ok_or("MIDI input is out of range.")? = true;
            }
        }
        let count = used.iter().filter(|&&assigned| assigned).count();
        if used[..count].contains(&false) {
            return Err(
                "Assign each MIDI input to notes, a pedal, a fader or a button without gaps.",
            );
        }
        Ok(count)
    }

    pub fn valid_range([min, max]: [u8; 2], floor: u8) -> bool {
        min >= floor && min <= max && max <= 127
    }

    pub fn mapping(&self) -> Velocity {
        self.response.prepare(self.velocity)
    }

    // The CLI and rack manifest use the same spelling. A fixed zero is
    // distinct from both bypass and following a currently unshifted keyboard.
    pub fn parse_transpose(value: &str) -> Result<Transpose, &'static str> {
        match value {
            "global" => Ok(Transpose::Global),
            "off" => Ok(Transpose::Off),
            _ => semitones(value)
                .map(Transpose::Custom)
                .ok_or("Layer transpose must be global, off or a whole number from −48 to 48."),
        }
    }

    pub fn transpose_setting(&self) -> String {
        match self.transpose {
            Transpose::Global => "global".into(),
            Transpose::Off => "off".into(),
            Transpose::Custom(shift) => format!("{shift:+}"),
        }
    }
}

impl<'a> Options<'a> {
    pub fn parse(args: &'a [String]) -> Result<Self, String> {
        let split = args
            .iter()
            .position(|s| s.starts_with("--"))
            .unwrap_or(args.len());
        let (ids, mut rest) = args.split_at(split);
        if !(1..=crate::midi::MAX_INPUTS).contains(&ids.len())
            || ids
                .iter()
                .enumerate()
                .any(|(i, id)| id.is_empty() || ids[..i].contains(id))
        {
            return Err(format!(
                "Choose 1 to {} distinct MIDI IDs from rindra inputs before the first option.",
                crate::midi::MAX_INPUTS
            ));
        }
        let position = |text: &str| {
            text.parse::<usize>()
                .ok()
                .filter(|n| (1..=ids.len()).contains(n))
                .map(|n| n - 1)
                .ok_or("Choose a listed MIDI input position starting at 1.")
        };
        let mut controller = None;
        #[cfg(target_os = "linux")]
        let mut inspect = false;
        let mut rack = None;
        let mut roots = vec![];
        let mut frames = None;
        let mut layers = Vec::new();
        let mut gains = Vec::new();
        let mut listen = None;
        let mut capture_id = None;
        let mut capture_pair = None;
        let mut pairs = Vec::new();
        let mut setup = Vec::new();
        let mut scenes = Vec::new();
        let mut global_start = None;
        let mut scene_settings = Vec::new();
        let mut buttons: Option<Vec<SceneButton>> = None;
        let mut panic_buttons: Option<Vec<crate::midi::Source>> = None;
        while let Some((flag, tail)) = rest.split_first() {
            #[cfg(target_os = "linux")]
            if flag == "--inspect" {
                if inspect {
                    return Err("Use --inspect only once.".into());
                }
                inspect = true;
                rest = tail;
                continue;
            }
            let Some((value, tail)) = tail.split_first() else {
                return Err(format!("Missing value for {flag}"));
            };
            rest = tail;
            match flag.as_str() {
                "--frames" if frames.is_none() => {
                    frames = Some(
                        value
                            .parse::<u32>()
                            .ok()
                            .filter(|&n| (1..=super::MAX_FRAMES as u32).contains(&n))
                            .ok_or("Expected 1 to 8192 frames.")?,
                    );
                }
                "--rack" if rack.is_none() && layers.is_empty() => {
                    rack = Some(PathBuf::from(value))
                }
                "--controller" if controller.is_none() => controller = Some(position(value)?),
                "--scene" => scenes.push(value.as_str()),
                "--panic-cc" => {
                    if value == "off" && panic_buttons.is_none() {
                        panic_buttons = Some(Vec::new());
                        continue;
                    }
                    if value == "off" || panic_buttons.as_ref().is_some_and(Vec::is_empty) {
                        return Err("Use --panic-cc off alone to clear saved Panic buttons.".into());
                    }
                    let [channel, cc, tail @ ..] = rest else {
                        return Err("Use --panic-cc INPUT CHANNEL CC.".into());
                    };
                    rest = tail;
                    let source = crate::midi::Source::parse(position(value)?, channel, cc)?;
                    panic_buttons.get_or_insert_default().push(source);
                }
                "--scene-cc" => {
                    if value == "off" && buttons.is_none() {
                        buttons = Some(Vec::new());
                        continue;
                    }
                    if value == "off" || buttons.as_ref().is_some_and(Vec::is_empty) {
                        return Err("Use --scene-cc off alone to clear saved buttons.".into());
                    }
                    let [channel, cc, target, tail @ ..] = rest else {
                        return Err("Use --scene-cc INPUT CHANNEL CC next|previous|N.".into());
                    };
                    rest = tail;
                    let button = SceneButton::parse(position(value)?, channel, cc, target)?;
                    buttons.get_or_insert_default().push(button);
                }
                "--start-transpose" if global_start.is_none() => global_start = Some(value),
                "--scene-setting" => {
                    let [key, setting, tail @ ..] = rest else {
                        return Err("Use --scene-setting N SETTING VALUE.".into());
                    };
                    rest = tail;
                    scene_settings.push((value, key, setting));
                }
                "--plugins" => roots.push(PathBuf::from(value)),
                "--mix" if listen.is_none() => listen = Some(value.as_str()),
                "--return"
                    if capture_id.is_none() && !value.is_empty() && !value.starts_with("--") =>
                {
                    capture_id = Some(value.clone());
                }
                "--return-pair" if capture_pair.is_none() => capture_pair = Some(value.parse()?),
                "--return" | "--return-pair" => {
                    return Err("Use --return AUDIO_ID [--return-pair N] once.".into());
                }
                "--pair" => {
                    let Some((name, tail)) = rest.split_first() else {
                        return Err("Use --pair N MIX.".into());
                    };
                    pairs.push((value.parse()?, name.as_str()));
                    rest = tail;
                }
                "--bus" | "--master" => {
                    let Some((arg, tail)) = rest.split_first() else {
                        return Err(format!("Missing second argument for {flag}."));
                    };
                    rest = tail;
                    setup.push(if flag == "--bus" {
                        Setup::Bus(value, arg)
                    } else {
                        Setup::Master(value, arg)
                    });
                }
                "--send" => {
                    let [to, level, tail @ ..] = rest else {
                        return Err("Use --send SOURCE BUS DB|mute|unmute|off.".into());
                    };
                    rest = tail;
                    setup.push(Setup::Send(value, to, level));
                }
                "--vst3" if layers.len() < 16 && rack.is_none() => {
                    gains.push(-18.0);
                    layers.push(Spec {
                        plugin: Plugin {
                            path: value.into(),
                            ..Default::default()
                        },
                        input: 0,
                        keys: Spec::ALL_KEYS,
                        velocity: [1, 127],
                        response: Response::default(),
                        transpose: Transpose::Global,
                        sustain: Sustain::default(),
                        main_fader: MainFader::Off,
                    });
                }
                _ => {
                    let spec = layers
                        .last_mut()
                        .ok_or("Put layer options after --vst3 BUNDLE.vst3.")?;
                    match flag.as_str() {
                        "--class" if spec.plugin.class.is_none() => {
                            spec.plugin.class = Some(value.clone())
                        }
                        "--preset" if spec.plugin.preset.is_none() => {
                            spec.plugin.preset = Some(value.into())
                        }
                        "--input" => spec.input = position(value)?,
                        "--main-fader" if spec.main_fader == MainFader::Off => {
                            let usage = "Use --main-fader INPUT CHANNEL CC FROM_DB TO_DB.";
                            let [channel, cc, from_db, to_db, tail @ ..] = rest else {
                                return Err(usage.into());
                            };
                            spec.main_fader = MainFader::Pickup {
                                input: position(value)?,
                                channel: channel.parse().map_err(|_| usage)?,
                                cc: cc.parse().map_err(|_| usage)?,
                                from_db: from_db.parse().map_err(|_| usage)?,
                                to_db: to_db.parse().map_err(|_| usage)?,
                            };
                            rest = tail;
                        }
                        "--pedal" => {
                            spec.sustain.source = match value.as_str() {
                                "own" => PedalSource::Own,
                                "off" => PedalSource::Off,
                                _ => PedalSource::Input(position(value)?),
                            }
                        }
                        "--pedal-entry" => {
                            spec.sustain.entry = match value.as_str() {
                                "immediate" => Entry::Immediate,
                                "next" => Entry::Next,
                                _ => {
                                    return Err(
                                        "Choose immediate or next for --pedal-entry.".into()
                                    );
                                }
                            }
                        }
                        "--gain" => {
                            *gains.last_mut().unwrap() = value
                                .parse()
                                .ok()
                                .filter(|n| (-60.0..=0.0).contains(n))
                                .ok_or("Gain must be −60 to 0 dB.")?
                        }
                        "--layer-transpose" => spec.transpose = Spec::parse_transpose(value)?,
                        "--velocity-curve" => {
                            spec.response.curve = velocity_curve(value, &mut rest)?
                        }
                        "--velocity-ramp" => {
                            let end = value
                                .parse()
                                .map_err(|_| "Use --velocity-ramp END with a MIDI velocity.")?;
                            spec.response.ramp_end = Some(end);
                        }
                        "--keys" | "--velocity" => {
                            let Some((max, tail)) = rest.split_first() else {
                                return Err(format!("Expected {flag} MIN MAX."));
                            };
                            rest = tail;
                            let (range, floor) = if flag == "--keys" {
                                (&mut spec.keys, 0)
                            } else {
                                (&mut spec.velocity, 1)
                            };
                            let invalid = || {
                                format!("Expected {flag} MIN MAX with {floor} ≤ MIN ≤ MAX ≤ 127.")
                            };
                            let (Ok(low), Ok(high)) = (value.parse(), max.parse()) else {
                                return Err(invalid());
                            };
                            if !Spec::valid_range([low, high], floor) {
                                return Err(invalid());
                            }
                            *range = [low, high];
                        }
                        _ => {
                            return Err(format!(
                                "Unknown or repeated option or too many layers: {flag}"
                            ));
                        }
                    }
                }
            }
        }
        let mut mix;
        if let Some(path) = rack {
            (layers, mix) = super::rack::load(&path)
                .map_err(|e| format!("Cannot open {} · {e}", path.display()))?;
        } else {
            if !roots.is_empty() {
                return Err("Use --plugins with --rack.".into());
            }
            // The range, curve and entry options may be given in any order.
            for (index, layer) in layers.iter().enumerate() {
                layer
                    .response
                    .validate(layer.velocity)
                    .map_err(|err| format!("Instrument {} · {err}", index + 1))?;
            }
            if layers.is_empty() {
                gains.resize(ids.len(), 0.0);
            }
            mix = Mix::stereo(gains);
        }
        if let Some(buttons) = buttons {
            mix.set_buttons(buttons);
        }
        if let Some(buttons) = panic_buttons {
            mix.set_panic_buttons(buttons);
        }
        if !layers.is_empty() {
            let count = Spec::input_count(&layers, mix.button_sources())?;
            // A spare controller can be opened before its first CC is known.
            // Keep it last so a save before confirmation has no input gap.
            if controller.is_some_and(|index| index != count) {
                return Err(
                    "Use --controller N for one extra MIDI input after the rack inputs.".into(),
                );
            }
            if ids.len() != count + usize::from(controller.is_some()) {
                return Err(format!(
                    "This rack requires {count} distinct MIDI inputs in order. Use --controller N for an extra input for MIDI Learn."
                ));
            }
            frames.get_or_insert(128);
        } else if controller.is_some() {
            return Err(
                "Use --controller N with a VST3 rack. All sine inputs already support MIDI Learn."
                    .into(),
            );
        }
        for edit in setup {
            mix.configure(edit)?;
        }
        if let Some(name) = listen {
            if !pairs.is_empty() {
                return Err(
                    "Choose either --mix NAME or explicit --pair N MIX assignments.".into(),
                );
            }
            pairs.push((Pair::default(), name));
        }
        let instruments = if layers.is_empty() {
            ids.len()
        } else {
            layers.len()
        };
        mix.define_scenes(&scenes, instruments)?;
        if let Some(value) = global_start {
            mix.set_global_start(value)?;
        }
        for (number, key, value) in scene_settings {
            mix.set_scene(number, key, value)?;
        }
        let routing = mix.resolve(instruments, &pairs)?;
        let midi_controls = MidiControls::prepare(&layers, &mix, instruments)?;
        if capture_pair.is_some() && capture_id.is_none() {
            return Err("Use --return-pair with --return AUDIO_ID.".into());
        }
        if capture_id.is_some() && !routing.has_return_output() {
            return Err("Route the return to an assigned monitor with --send return monitor DB and --mix monitor or --pair N monitor.".into());
        }
        let capture = capture_id.map(|id| Request {
            id,
            pair: capture_pair,
        });
        Ok(Self {
            ids,
            #[cfg(target_os = "linux")]
            inspect,
            frames,
            capture,
            layers,
            roots,
            mix,
            routing,
            midi_controls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_options_apply_only_to_the_selected_instrument() {
        let args = "a b --vst3 Piano.vst3 --preset Grand.vstpreset --gain -9 --keys 60 127 \
            --velocity 50 127 --vst3 Bass.vst3 --input 2"
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let options = Options::parse(&args).unwrap();
        assert_eq!(options.frames, Some(128));
        let [piano, bass] = options.layers.as_slice() else {
            panic!()
        };
        assert_eq!(
            piano.plugin.preset.as_deref(),
            Some(std::path::Path::new("Grand.vstpreset"))
        );
        assert!(bass.plugin.preset.is_none());
        assert_eq!((piano.input, bass.input), (0, 1));
        assert_eq!(piano.keys, [60, 127]);
        assert_eq!(bass.keys, [0, 127]);
        assert_eq!(options.mix, Mix::stereo([-9.0, -18.0]));
        assert_eq!(piano.mapping().map(49), None);
        assert_eq!(piano.mapping().map(50), Some(50));
        assert_eq!(bass.mapping().map(49), Some(49));
    }

    #[test]
    fn main_faders_can_share_a_dedicated_input_and_reverse_the_range() {
        let args: Vec<_> = "keys surface --vst3 piano --main-fader 2 16 119 -60 0 \
            --vst3 pad --main-fader 2 16 119 0 -9.5 --vst3 bass"
            .split_whitespace()
            .map(String::from)
            .collect();
        let options = Options::parse(&args).unwrap();
        assert_eq!(
            options.layers[1].main_fader,
            MainFader::Pickup {
                input: 1,
                channel: 16,
                cc: 119,
                from_db: 0.0,
                to_db: -9.5,
            }
        );
        assert_eq!(options.layers[2].main_fader, MainFader::Off);
    }

    #[test]
    fn main_faders_require_a_valid_source_range_and_direct_send() {
        for mapping in [
            "2 1 21 -24 0",
            "1 0 21 -24 0",
            "1 17 21 -24 0",
            "1 1 64 -24 0",
            "1 1 120 -24 0",
            "1 1 21 NaN 0",
            "1 1 21 -60 1",
            "1 1 21 -61 0",
            "1 1 21 -5 -5",
            "1 1 21 -24",
            "1 1 21 -24 0 --main-fader 1 2 21 -24 0",
            "1 1 21 -24 0 --send 1 main off",
        ] {
            let args: Vec<_> = format!("kb --vst3 piano --main-fader {mapping}")
                .split_whitespace()
                .map(String::from)
                .collect();
            assert!(Options::parse(&args).is_err(), "{mapping}");
        }
    }

    #[test]
    fn pedal_selection_follows_the_note_channel_and_final_input_assignment() {
        use rindra_core::{Pedal, Source};

        let args: Vec<_> = "a b c --vst3 piano --input 2 \
            --vst3 organ --pedal-entry next --pedal 1 --input 2 \
            --vst3 pad --pedal 3 --pedal-entry immediate \
            --vst3 bass --pedal off --vst3 strings --pedal own --input 2"
            .split_whitespace()
            .map(String::from)
            .collect();
        let options = Options::parse(&args).unwrap();
        for channel in 1..=16 {
            let source = |input| Source { input, channel };
            let routes = options
                .layers
                .iter()
                .map(|spec| spec.sustain.route(source(spec.input)))
                .collect::<Vec<_>>();
            assert_eq!(
                routes,
                [
                    Pedal::Immediate(source(1)),
                    Pedal::NextPress(source(0)),
                    Pedal::Immediate(source(2)),
                    Pedal::Ignore,
                    Pedal::Immediate(source(1)),
                ]
            );
        }
    }

    #[test]
    fn curves_apply_after_entry_and_use_the_original_velocity_for_each_range() {
        let args: Vec<_> =
            "kb --vst3 a --velocity-curve soft --velocity-ramp 110 --velocity 80 127 \
            --vst3 b --velocity 80 127 --velocity-curve hard --velocity-ramp 110 \
            --vst3 c --velocity 80 110 --velocity-curve fixed 40 \
            --vst3 d --velocity-curve linear --vst3 e"
                .split_whitespace()
                .map(String::from)
                .collect();
        let options = Options::parse(&args).unwrap();
        let [a, b, c, d, e] = options.layers.as_slice() else {
            panic!()
        };
        let (soft, hard, fixed) = (a.mapping(), b.mapping(), c.mapping());
        for (v, expected) in [
            (0, [None, None, None]),
            (79, [None, None, None]),
            (80, [Some(1), Some(1), Some(40)]),
            // Rounding before the soft curve would give 23 instead of 22.
            (81, [Some(22), Some(1), Some(40)]),
            (90, [Some(69), Some(11), Some(40)]),
            (110, [Some(118), Some(95), Some(40)]),
            (111, [Some(119), Some(97), None]),
            (127, [Some(127), Some(127), None]),
        ] {
            assert_eq!([soft.map(v), hard.map(v), fixed.map(v)], expected, "{v}");
        }
        assert_eq!(d.response, Response::default());
        assert_eq!(e.response, Response::default());
    }

    #[test]
    fn single_velocity_layers_allow_the_full_fixed_output_range() {
        let args: Vec<_> = "kb --vst3 a --velocity 1 1 --velocity-curve fixed 127 \
            --vst3 b --velocity-curve fixed 1 --velocity 127 127"
            .split_whitespace()
            .map(String::from)
            .collect();
        let options = Options::parse(&args).unwrap();
        let low = options.layers[0].mapping();
        let high = options.layers[1].mapping();
        for v in 0..=127 {
            assert_eq!(low.map(v), (v == 1).then_some(127));
            assert_eq!(high.map(v), (v == 127).then_some(1));
        }
    }

    #[test]
    fn layer_transpose_defaults_to_global_and_accepts_fixed_semitones() {
        let args: Vec<_> = "kb --vst3 a --layer-transpose off --vst3 b --layer-transpose -48 \
            --vst3 c --layer-transpose +48 --vst3 d --layer-transpose 0 \
            --vst3 e --layer-transpose global --vst3 f"
            .split_whitespace()
            .map(String::from)
            .collect();
        let options = Options::parse(&args).unwrap();
        let settings: Vec<_> = options.layers.iter().map(|s| s.transpose).collect();
        assert_eq!(
            settings,
            [
                Transpose::Off,
                Transpose::Custom(-48),
                Transpose::Custom(48),
                Transpose::Custom(0),
                Transpose::Global,
                Transpose::Global
            ]
        );
    }

    #[test]
    fn rejects_ambiguous_routes_and_unsafe_levels() {
        for args in [
            "a a",
            "a --mix missing",
            "a --bus group keys --mix keys",
            "a --bus output main",
            "a --bus monitor return",
            "a --bus monitor 2",
            "a --bus other room",
            "a --bus group keys --send keys keys -10",
            "a --bus group keys --send 1 keys 0 --send keys main 6",
            "a --bus group keys --send return keys 0 --send keys main 0",
            "a --send return main -60",
            "a --return-pair 1",
            "a --return source --mix monitor",
            "a --return source --send return monitor -6",
            "a --return source --send return main -6",
            "a --return source --return other --send return monitor -6 --mix monitor",
            "a --return source --return-pair 1 --return-pair 2 --send return monitor -6 --mix monitor",
            "a --send monitor main 0",
            "a --send 1 missing 0",
            "a --send 2 monitor 0",
            "a --send 01 monitor 0",
            "a --send 1 monitor NaN",
            "a --send 1 monitor",
            "a --master main -61",
            "a --master monitor inf",
            "a --master missing mute",
            "a --send 1 main off --send 1 main off",
            "a --send 1 main off --send 1 main unmute",
            "a --mix main --mix monitor",
            "a --pair",
            "a --pair 1",
            "a --pair 0 monitor",
            "a --pair 1 missing",
            "a --pair 1 main --pair 1 monitor",
            "a --pair 1 main --pair 2 main",
            "a --pair 1 main --mix monitor",
            "a --mix main --pair 2 monitor",
            "a --bus group keys --pair 1 main --pair 2 keys",
            "a --plugins test",
            "a --rack x --vst3 A.vst3",
            "a --vst3 A.vst3 --rack x",
            "a --frames 0",
            "a b --vst3 A.vst3",
            "a b --controller 2",
            "a b --vst3 A.vst3 --controller 1",
            "a b --vst3 A.vst3 --controller 2 --controller 2",
            "a b --vst3 A.vst3 --pedal 2 --controller 2",
            "a b c --vst3 A.vst3 --controller 3",
            "a --vst3 B.vst3 --input 2",
            "a --start-transpose 49",
            "a --start-transpose -49",
            "a --start-transpose 1 --start-transpose 2",
            "a --scene-setting 1 start",
            "a --scene-setting 0 remember-main on",
            "a --scene-setting 2 remember-transpose off",
            "a --scene-setting 1 remember-main yes",
            "a --scene-setting 1 remember-transpose 0",
            "a --scene-setting 1 start -49",
            "a --scene-setting 1 start +49",
            "a --scene-setting 1 start default",
            "a --scene-setting 1 unknown off",
            "a --panic-cc 1 1",
            "a --panic-cc 2 1 80",
            "a --panic-cc 1 0 80",
            "a --panic-cc 1 17 80",
            "a --panic-cc 1 1 64",
            "a --panic-cc 1 1 120",
            "a --panic-cc 1 1 80 --panic-cc 1 1 80",
            "a --panic-cc 1 1 80 --panic-cc off",
            "a --panic-cc off --panic-cc 1 1 80",
            "a --panic-cc 1 1 80 --scene-cc 1 1 80 next",
            "a --vst3 piano --main-fader 1 1 21 -24 0 --panic-cc 1 1 21",
            "a b c --vst3 piano --panic-cc 3 1 80",
            "a --scene-cc 1 1 80",
            "a --scene-cc 0 1 80 next",
            "a --scene-cc 2 1 80 next",
            "a --scene-cc 1 0 80 next",
            "a --scene-cc 1 17 80 previous",
            "a --scene-cc 1 1 64 next",
            "a --scene-cc 1 1 120 1",
            "a --scene-cc 1 1 80 0",
            "a --scene-cc 1 1 80 2",
            "a --scene-cc 1 1 80 other",
            "a --scene-cc 1 1 80 next --scene-cc 1 1 80 previous",
            "a --scene-cc 1 1 80 next --scene-cc off",
            "a --scene-cc off --scene-cc 1 1 80 next",
            "a --vst3 piano --main-fader 1 1 21 -24 0 --scene-cc 1 1 21 next",
            "a b c --vst3 piano --scene-cc 3 1 80 next",
            "a --scene",
            "a --scene 0",
            "a --scene 2",
            "a --scene 1,1",
            "a --scene 1 --scene 1,",
            "a --vst3 B.vst3 --scene 1,2",
            "a --pedal off",
            "a --pedal-entry next",
            "a --vst3 B.vst3 --pedal 0",
            "a --vst3 B.vst3 --pedal 2",
            "a --vst3 B.vst3 --pedal unknown",
            "a b c --vst3 B.vst3 --pedal 3",
            "a --vst3 B.vst3 --pedal-entry bad",
            "a --vst3 B.vst3 --pedal off --pedal-entry next",
            "a --vst3 B.vst3 --pedal-entry next --pedal off",
            "a --vst3 B.vst3 --gain NaN",
            "a --vst3 B.vst3 --gain 6",
            "a --vst3 B.vst3 --velocity 80 32",
            "a --vst3 B.vst3 --velocity 0 127",
            "a --velocity-curve hard",
            "a --velocity-ramp 100",
            "a --vst3 B.vst3 --velocity-curve unknown",
            "a --vst3 B.vst3 --velocity-curve fixed",
            "a --vst3 B.vst3 --velocity-curve fixed 0",
            "a --vst3 B.vst3 --velocity-curve fixed 128",
            "a --vst3 B.vst3 --velocity-curve fixed 3.5",
            "a --vst3 B.vst3 --velocity 80 127 --velocity-curve fixed 96 --velocity-ramp 110",
            "a --vst3 B.vst3 --velocity-ramp 110",
            "a --vst3 B.vst3 --velocity 80 127 --velocity-ramp bad",
            "a --vst3 B.vst3 --velocity 80 127 --velocity-ramp 80",
            "a --vst3 B.vst3 --velocity-ramp 101 --velocity 80 100",
            "a --vst3 B.vst3 --velocity 127 127 --velocity-ramp 127",
            "a --keys 0 60",
            "a --vst3 B.vst3 --keys 60",
            "a --vst3 B.vst3 --keys 61 60",
            "a --vst3 B.vst3 --keys 0 128",
            "a --vst3 B.vst3 --keys -1 127",
            "a --vst3 B.vst3 --keys C4 127",
            "a --vst3 B.vst3 --keys 0 bad",
            "a --layer-transpose off",
            "a --rack x --layer-transpose 12",
            "a --vst3 B.vst3 --layer-transpose",
            "a --vst3 B.vst3 --layer-transpose custom",
            "a --vst3 B.vst3 --layer-transpose 2.5",
            "a --vst3 B.vst3 --layer-transpose -49",
            "a --vst3 B.vst3 --layer-transpose 49",
        ] {
            let input = args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert!(Options::parse(&input).is_err(), "{args}");
        }
    }
}
