use crate::plugins::live::Plugin;
use rindra_core::{Curve, Velocity};

pub(super) struct Options<'a> {
    pub ids: &'a [String],
    pub frames: Option<u32>,
    pub layers: Vec<Spec>,
}

pub(super) struct Spec {
    pub plugin: Plugin,
    pub input: usize,
    pub gain_db: f32,
    pub velocity: Velocity,
}

impl<'a> Options<'a> {
    pub fn parse(args: &'a [String]) -> Result<Self, String> {
        let split = args
            .iter()
            .position(|s| s.starts_with("--"))
            .unwrap_or(args.len());
        let (ids, mut rest) = args.split_at(split);
        if ids.is_empty()
            || ids
                .iter()
                .enumerate()
                .any(|(i, id)| id.is_empty() || ids[..i].contains(id))
        {
            return Err(
                "Choose distinct MIDI IDs from rindra inputs before the first option.".into(),
            );
        }
        let mut frames = None;
        let mut layers = Vec::new();
        while let Some((flag, tail)) = rest.split_first() {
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
                "--vst3" if layers.len() < 16 => layers.push(Spec {
                    plugin: Plugin {
                        path: value.into(),
                        ..Default::default()
                    },
                    input: 0,
                    gain_db: -18.0,
                    velocity: Velocity::default(),
                }),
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
                        "--input" => {
                            spec.input = value
                                .parse::<usize>()
                                .ok()
                                .filter(|n| (1..=ids.len()).contains(n))
                                .ok_or("Choose the input position starting at 1.")?
                                - 1
                        }
                        "--gain" => {
                            spec.gain_db = value
                                .parse()
                                .ok()
                                .filter(|n| (-60.0..=0.0).contains(n))
                                .ok_or("Gain must be −60 to 0 dB.")?
                        }
                        "--velocity" => {
                            let Some((max, tail)) = rest.split_first() else {
                                return Err("Expected --velocity MIN MAX.".into());
                            };
                            rest = tail;
                            spec.velocity = Velocity::new(
                                value.parse().unwrap_or(0),
                                max.parse().unwrap_or(0),
                                None,
                                Curve::Linear,
                            )
                            .ok_or("Expected an inclusive velocity range from 1 to 127.")?;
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
        if !layers.is_empty() {
            if (0..ids.len()).any(|i| !layers.iter().any(|s| s.input == i)) {
                return Err("Assign each listed keyboard to a layer with --input N.".into());
            }
            frames.get_or_insert(128);
        }
        Ok(Self {
            ids,
            frames,
            layers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_options_apply_only_to_the_selected_instrument() {
        let args = "a b --vst3 Piano.vst3 --preset Grand.vstpreset --gain -9 --velocity 50 127 --vst3 Bass.vst3 --input 2"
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
        assert_eq!((piano.input, piano.gain_db), (0, -9.0));
        assert_eq!((bass.input, bass.gain_db), (1, -18.0));
        assert_eq!(piano.velocity.map(49), None);
        assert_eq!(piano.velocity.map(50), Some(50));
        assert_eq!(bass.velocity.map(49), Some(49));
    }

    #[test]
    fn rejects_ambiguous_routes_and_unsafe_levels() {
        for args in [
            "a a",
            "a --frames 0",
            "a b --vst3 A.vst3",
            "a --vst3 B.vst3 --input 2",
            "a --vst3 B.vst3 --gain NaN",
            "a --vst3 B.vst3 --gain 6",
            "a --vst3 B.vst3 --velocity 80 32",
        ] {
            let input = args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert!(Options::parse(&input).is_err(), "{args}");
        }
    }
}
