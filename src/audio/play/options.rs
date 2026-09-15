use crate::plugins::live::Plugin;
use rindra_core::{Curve, Velocity};
use std::path::PathBuf;

pub(super) struct Options<'a> {
    pub ids: &'a [String],
    pub frames: Option<u32>,
    pub layers: Vec<Spec>,
    pub roots: Vec<PathBuf>,
}

#[derive(Clone)]
pub(super) struct Spec {
    pub plugin: Plugin,
    pub input: usize,
    pub gain_db: f32,
    pub velocity: [u8; 2],
}

impl Spec {
    pub fn valid_range([min, max]: [u8; 2]) -> bool {
        min > 0 && min <= max && max <= 127
    }
    pub fn mapping(&self) -> Velocity {
        Velocity::new(self.velocity[0], self.velocity[1], None, Curve::Linear).unwrap()
    }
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
        let mut rack = None;
        let mut roots = vec![];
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
                "--rack" if rack.is_none() && layers.is_empty() => {
                    rack = Some(PathBuf::from(value))
                }
                "--plugins" => roots.push(PathBuf::from(value)),
                "--vst3" if layers.len() < 16 && rack.is_none() => layers.push(Spec {
                    plugin: Plugin {
                        path: value.into(),
                        ..Default::default()
                    },
                    input: 0,
                    gain_db: -18.0,
                    velocity: [1, 127],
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
                            spec.velocity = [value.parse().unwrap_or(0), max.parse().unwrap_or(0)];
                            if !Spec::valid_range(spec.velocity) {
                                return Err(
                                    "Expected an inclusive velocity range from 1 to 127.".into()
                                );
                            }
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
        if let Some(path) = rack {
            layers = super::rack::load(&path)
                .map_err(|e| format!("Cannot open {} · {e}", path.display()))?;
            let count = layers.iter().map(|s| s.input).max().unwrap() + 1;
            if ids.len() != count {
                return Err(format!(
                    "This rack requires {count} distinct MIDI inputs in order."
                ));
            }
        } else if !roots.is_empty() {
            return Err("Use --plugins with --rack.".into());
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
            roots,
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
        assert_eq!(piano.mapping().map(49), None);
        assert_eq!(piano.mapping().map(50), Some(50));
        assert_eq!(bass.mapping().map(49), Some(49));
    }

    #[test]
    fn rejects_ambiguous_routes_and_unsafe_levels() {
        for args in [
            "a a",
            "a --plugins test",
            "a --rack x --vst3 A.vst3",
            "a --vst3 A.vst3 --rack x",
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
