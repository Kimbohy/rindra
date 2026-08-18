//! Finite device check. Prepare waveforms before stream creation and publish
//! counters to the control thread without printing or locking in the callback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use super::{BACKEND, outputs};

#[derive(Default, Debug)]
struct Options {
    frames: Option<u32>,
    tone: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--tone" if !options.tone => options.tone = true,
                "--frames" if options.frames.is_none() => {
                    options.frames = Some(match args.next().and_then(|n| n.parse().ok()) {
                        Some(n @ 1..=8192) => n,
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
    let mut matches = outputs()?.into_iter().filter(|o| o.id.to_string() == id);
    let output = matches.next().ok_or_else(|| {
        format!("Output '{id}' is unavailable. Main stays silent. Run rindra outputs.")
    })?;
    if matches.next().is_some() {
        return Err("More than one output has this ID. Main stays silent.".into());
    }
    let format = output
        .device
        .default_output_config()
        .map_err(|e| e.to_string())?;
    let mut config = format.config();
    if config.channels != 2 || !(8000..=384000).contains(&config.sample_rate) {
        return Err(format!(
            "The check needs a stereo endpoint at 8–384 kHz. Found {} channels at {} Hz.",
            config.channels, config.sample_rate
        ));
    }
    if let Some(n) = options.frames {
        config.buffer_size = BufferSize::Fixed(n);
    }
    let mode = if options.tone {
        "Quiet tone · left then right"
    } else {
        "Silence"
    };
    println!("{} · {} · {mode}", BACKEND.name(), output.name);
    println!(
        "Stream · {} Hz · {} · requested buffer {:?}",
        config.sample_rate,
        format.sample_format(),
        config.buffer_size
    );
    match format.sample_format() {
        SampleFormat::F32 => run::<f32>(&output.device, config, options.tone),
        SampleFormat::I16 => run::<i16>(&output.device, config, options.tone),
        SampleFormat::I24 => run::<cpal::I24>(&output.device, config, options.tone),
        SampleFormat::I32 => run::<i32>(&output.device, config, options.tone),
        other => Err(format!("Unsupported output format {other}.")),
    }
}

struct Signal {
    tone: Vec<f32>,
    rate: usize,
    position: usize,
}

impl Signal {
    fn new(rate: u32, audible: bool) -> Self {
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
        }
    }

    fn render<T: SizedSample + FromSample<f32>>(&mut self, output: &mut [T]) {
        output.fill(T::EQUILIBRIUM);
        let frames = output.len() / 2;
        for (channel, start) in [self.rate / 4, self.rate].into_iter().enumerate() {
            let first = self.position.max(start);
            let end = (self.position + frames).min(start + self.tone.len());
            for i in first..end {
                output[(i - self.position) * 2 + channel] = T::from_sample(self.tone[i - start]);
            }
        }
        self.position += frames;
    }
}

struct Status {
    callbacks: AtomicU32,
    min: AtomicU32,
    max: AtomicU32,
    frames: AtomicU64,
    worst_ns: AtomicU64,
    over_budget: AtomicU32,
    xruns: AtomicU32,
    realtime_denied: AtomicBool,
    closing: AtomicBool,
    failed: AtomicBool,
}

impl Status {
    fn new() -> Self {
        Self {
            callbacks: AtomicU32::new(0),
            min: AtomicU32::new(u32::MAX),
            max: AtomicU32::new(0),
            frames: AtomicU64::new(0),
            worst_ns: AtomicU64::new(0),
            over_budget: AtomicU32::new(0),
            xruns: AtomicU32::new(0),
            realtime_denied: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        }
    }

    fn report_error(&self, kind: ErrorKind) {
        match kind {
            // PipeWire reports Unconnected even for our own stream teardown.
            ErrorKind::DeviceNotAvailable if self.closing.load(Relaxed) => (),
            ErrorKind::RealtimeDenied => self.realtime_denied.store(true, Relaxed),
            ErrorKind::Xrun => {
                self.xruns.fetch_add(1, Relaxed);
            }
            // Includes device changes. Never retry on the default endpoint.
            _ => self.failed.store(true, Relaxed),
        }
    }

    fn record(&self, frames: u32, ns: u64, rate: u32) {
        if frames == 0 {
            return;
        }
        self.min.fetch_min(frames, Relaxed);
        self.max.fetch_max(frames, Relaxed);
        self.worst_ns.fetch_max(ns, Relaxed);
        if ns > u64::from(frames) * 1_000_000_000 / u64::from(rate) {
            self.over_budget.fetch_add(1, Relaxed);
        }
        self.callbacks.fetch_add(1, Relaxed);
        self.frames.fetch_add(u64::from(frames), Relaxed);
    }
}

fn run<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    tone: bool,
) -> Result<(), String> {
    let mut signal = Signal::new(config.sample_rate, tone);
    let status = Arc::new(Status::new());
    let audio = Arc::clone(&status);
    let errors = Arc::clone(&status);
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let start = Instant::now();
                if audio.failed.load(Relaxed) || audio.closing.load(Relaxed) {
                    data.fill(T::EQUILIBRIUM);
                    return;
                }
                signal.render(data);
                audio.record(
                    (data.len() / 2) as u32,
                    start.elapsed().as_nanos() as u64,
                    config.sample_rate,
                );
            },
            move |error| errors.report_error(error.kind()),
            Some(Duration::from_secs(3)),
        )
        .map_err(|e| format!("Cannot open the selected output: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Cannot start the selected output: {e}"))?;
    let goal = 2 * u64::from(config.sample_rate);
    // A removed PipeWire node can stop producing callbacks without a device
    // error. Watch progress on the control thread, leaving long buffers time.
    let mut last_progress = Instant::now();
    let timeout = last_progress + Duration::from_secs(6);
    let mut previous = 0;
    while !status.failed.load(Relaxed) && Instant::now() < timeout {
        let frames = status.frames.load(Relaxed);
        if frames >= goal {
            break;
        }
        if frames != previous {
            previous = frames;
            last_progress = Instant::now();
        } else if frames != 0 {
            let period = f64::from(status.max.load(Relaxed)) / f64::from(config.sample_rate);
            if last_progress.elapsed() >= Duration::from_secs_f64((3.0 * period).max(0.5)) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    status.closing.store(true, Relaxed);
    drop(stream);
    if status.realtime_denied.load(Relaxed) {
        eprintln!("The system declined real-time scheduling.");
    }
    if status.callbacks.load(Relaxed) > 0 {
        println!(
            "Observed · {} callbacks · {}–{} frames · {} frames total",
            status.callbacks.load(Relaxed),
            status.min.load(Relaxed),
            status.max.load(Relaxed),
            status.frames.load(Relaxed)
        );
        println!(
            "Worst render · {:.3} ms · {} over budget · {} reported xruns",
            status.worst_ns.load(Relaxed) as f64 / 1_000_000.0,
            status.over_budget.load(Relaxed),
            status.xruns.load(Relaxed)
        );
    }
    if status.failed.load(Relaxed) {
        Err("Output lost or invalidated. Stopped without switching devices.".into())
    } else if status.frames.load(Relaxed) < goal {
        Err("The selected output stopped responding. Check the device and run rindra outputs. Main stays silent.".into())
    } else if status.xruns.load(Relaxed) > 0 || status.over_budget.load(Relaxed) > 0 {
        Err("Stream interruptions or late renders detected.".into())
    } else {
        Ok(())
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
            "--louder",
        ] {
            let args: Vec<_> = invalid.split_whitespace().map(str::to_owned).collect();
            assert!(Options::parse(&args).is_err(), "{invalid}");
        }
    }

    #[test]
    fn silent_check_clears_every_sample_including_reused_buffers() {
        let mut signal = Signal::new(48000, false);
        let mut data = [i16::MAX; 256];
        for _ in 0..760 {
            data.fill(i16::MAX);
            signal.render(&mut data);
            assert_eq!(data, [0; 256]);
        }
    }

    #[test]
    fn tone_is_faded_bounded_and_stereo_across_variable_callbacks() {
        for rate in [44_100, 48_000] {
            let mut signal = Signal::new(rate, true);
            let mut data = vec![f32::NAN; rate as usize * 4];
            let mut tail = data.as_mut_slice();
            for n in [17, 64, 513, 128].into_iter().cycle() {
                if tail.is_empty() {
                    break;
                }
                let (output, remaining) = tail.split_at_mut((n * 2).min(tail.len()));
                signal.render(output);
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

    #[test]
    fn status_tracks_timing_and_distinguishes_teardown_from_device_loss() {
        let status = Status::new();
        status.record(0, 100, 48_000);
        status.record(48, 1_000_001, 48_000);
        status.record(96, 1_500_000, 48_000);
        assert_eq!(status.callbacks.load(Relaxed), 2);
        assert_eq!(status.frames.load(Relaxed), 144);
        assert_eq!(status.min.load(Relaxed), 48);
        assert_eq!(status.max.load(Relaxed), 96);
        assert_eq!(status.over_budget.load(Relaxed), 1);
        assert_eq!(status.worst_ns.load(Relaxed), 1_500_000);
        status.report_error(ErrorKind::Xrun);
        status.report_error(ErrorKind::RealtimeDenied);
        assert_eq!(status.xruns.load(Relaxed), 1);
        assert!(status.realtime_denied.load(Relaxed));
        assert!(!status.failed.load(Relaxed));
        status.report_error(ErrorKind::DeviceNotAvailable);
        assert!(status.failed.load(Relaxed));
        let closing = Status::new();
        closing.closing.store(true, Relaxed);
        closing.report_error(ErrorKind::DeviceNotAvailable);
        assert!(!closing.failed.load(Relaxed));
        closing.report_error(ErrorKind::DeviceChanged);
        assert!(closing.failed.load(Relaxed));
    }
}
