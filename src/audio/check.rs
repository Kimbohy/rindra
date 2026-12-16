//! Two-second silent or quiet stereo check.
use super::stream::{self, Pair, Render};
use cpal::{FromSample, SizedSample};
use std::time::Instant;

#[derive(Default, Debug)]
struct Options {
    frames: Option<u32>,
    tone: bool,
    pair: Option<Pair>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--tone" if !options.tone => options.tone = true,
                "--pair" if options.pair.is_none() => {
                    options.pair = Some(args.next().ok_or("Expected --pair N.")?.parse()?);
                }
                "--frames" if options.frames.is_none() => {
                    options.frames = Some(match args.next().and_then(|n| n.parse().ok()) {
                        Some(n) if (1..=rindra_transport::MAX_FRAMES as u32).contains(&n) => n,
                        _ => return Err("Expected --frames followed by 1 to 8192 frames.".into()),
                    });
                }
                _ => return Err(format!("Unknown or repeated option: {flag}")),
            }
        }
        Ok(options)
    }
}

pub fn check(id: &str, args: &[String]) -> Result<(), String> {
    let options = Options::parse(args)?;
    let endpoint = stream::prepare(id, options.frames)?;
    let rate = endpoint.config.sample_rate;
    let channels = usize::from(endpoint.config.channels);
    let pair = options.pair.unwrap_or_default();
    pair.validate(channels)?;
    let mode = if options.tone {
        "Quiet tone · left then right"
    } else {
        "Silence"
    };
    println!("{mode} · {pair}");
    let mut started = None;
    let signal = Signal::new(rate, options.tone, channels, pair);
    stream::start(endpoint, signal, |frames| {
        if started.get_or_insert_with(Instant::now).elapsed().as_secs() >= 6 {
            return Err("Output check timed out.".into());
        }
        Ok(frames >= 2 * u64::from(rate))
    })
}

struct Signal {
    tone: Vec<f32>,
    rate: usize,
    position: usize,
    channels: usize,
    pair: Pair,
}

impl Signal {
    fn new(rate: u32, audible: bool, channels: usize, pair: Pair) -> Self {
        let rate = rate as usize;
        // 400 ms of 440 Hz at -40 dBFS peak with a 10 ms fade at either end.
        let len = if audible { rate * 2 / 5 } else { 0 };
        let tone = (0..len)
            .map(|i| {
                let envelope = (i.min(len - 1 - i) as f32 / (rate / 100) as f32).min(1.0);
                let phase = std::f32::consts::TAU * 440.0 * i as f32 / rate as f32;
                0.01 * phase.sin() * envelope
            })
            .collect();
        Self {
            tone,
            rate,
            position: 0,
            channels,
            pair,
        }
    }
}

impl Render for Signal {
    fn render<T: SizedSample + FromSample<f32>>(&mut self, output: &mut [T], _: Instant) {
        output.fill(T::EQUILIBRIUM);
        let frames = output.len() / self.channels;
        for (channel, start) in [self.rate / 4, self.rate].into_iter().enumerate() {
            let first = self.position.max(start);
            let end = (self.position + frames).min(start + self.tone.len());
            for i in first..end {
                output[(i - self.position) * self.channels + self.pair.first() + channel] =
                    T::from_sample(self.tone[i - start]);
            }
        }
        self.position += frames;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_requires_an_explicit_tone_request_and_valid_frame_size() {
        let defaults = Options::parse(&[]).unwrap();
        assert!(!defaults.tone);
        assert_eq!(defaults.frames, None);
        let request = Options::parse(&["--frames".into(), "128".into(), "--tone".into()]).unwrap();
        assert!(request.tone);
        assert_eq!(request.frames, Some(128));
        for invalid in [
            "--frames",
            "--frames 0",
            "--frames -1",
            "--frames NaN",
            "--tone --tone",
            "--frames 64 --frames 128",
            "--pair",
            "--pair 0",
            "--pair 33",
            "--pair 1 --pair 2",
            "--louder",
        ] {
            let args: Vec<_> = invalid.split_whitespace().map(str::to_owned).collect();
            assert!(Options::parse(&args).is_err(), "{invalid}");
        }
    }

    #[test]
    fn second_pair_uses_the_full_device_stride_and_leaves_other_channels_silent() {
        let pair = Options::parse(&["--pair".into(), "2".into()])
            .unwrap()
            .pair
            .unwrap();
        assert!(pair.validate(3).is_err());
        assert!(pair.validate(4).is_ok());
        let mut signal = Signal::new(48000, true, 5, pair);
        let mut reference = Signal::new(48000, true, 2, Pair::default());
        let now = Instant::now();
        for _ in 0..800 {
            let mut multi = [1.0f32; 5 * 128];
            let mut stereo = [0.0f32; 2 * 128];
            signal.render(&mut multi, now);
            reference.render(&mut stereo, now);
            for (out, expected) in multi
                .as_chunks::<5>()
                .0
                .iter()
                .zip(stereo.as_chunks::<2>().0)
            {
                assert_eq!(*out, [0.0, 0.0, expected[0], expected[1], 0.0]);
            }
        }
    }

    #[test]
    fn silent_check_clears_every_sample_including_reused_buffers() {
        let mut signal = Signal::new(48000, false, 2, Pair::default());
        let mut data = [i16::MAX; 256];
        for _ in 0..760 {
            data.fill(i16::MAX);
            signal.render(&mut data, Instant::now());
            assert_eq!(data, [0; 256]);
        }
    }

    #[test]
    fn tone_is_faded_bounded_and_stereo_across_variable_callbacks() {
        for rate in [44_100, 48_000] {
            let mut signal = Signal::new(rate, true, 2, Pair::default());
            let mut data = vec![f32::NAN; rate as usize * 4];
            let mut tail = data.as_mut_slice();
            for n in [17, 64, 513, 128].into_iter().cycle() {
                if tail.is_empty() {
                    break;
                }
                let (output, remaining) = tail.split_at_mut((n * 2).min(tail.len()));
                signal.render(output, Instant::now());
                tail = remaining;
            }
            let mut peaks = [0.0_f32; 2];
            for (i, frame) in data.as_chunks::<2>().0.iter().enumerate() {
                for (channel, start) in [rate as usize / 4, rate as usize].into_iter().enumerate() {
                    let sample = frame[channel].abs();
                    let end = start + rate as usize * 2 / 5;
                    if i <= start || i >= end - 1 {
                        assert_eq!(sample, 0.0);
                    } else {
                        assert!(sample <= 0.01);
                        peaks[channel] = peaks[channel].max(sample);
                    }
                }
            }
            assert!(peaks.iter().all(|&peak| peak > 0.0099));
        }
    }
}
