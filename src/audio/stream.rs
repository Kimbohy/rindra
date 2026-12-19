//! Single-device output stream. Prepare all storage before starting the callback.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use super::{BACKEND, Direction, devices};

// PipeWire's SPA_AUDIO_MAX_CHANNELS. Bound the native adapter's scratch
// space independently of the number of logical buses in a rack.
pub(super) const MAX_PAIRS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Pair(usize);

impl std::str::FromStr for Pair {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.parse::<usize>() {
            Ok(n @ 1..=MAX_PAIRS) => Ok(Self(n - 1)),
            _ => Err(format!("Choose a stereo pair from 1 to {MAX_PAIRS}.")),
        }
    }
}

impl Pair {
    pub fn first(self) -> usize {
        self.0 * 2
    }

    pub fn validate(self, channels: usize) -> Result<(), String> {
        if self.first() + 1 >= channels {
            return Err(format!("Cannot use {self} on a {channels}-channel output."));
        }
        Ok(())
    }
}

impl std::fmt::Display for Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "pair {} (channels {}–{})",
            self.0 + 1,
            self.first() + 1,
            self.first() + 2
        )
    }
}

pub(super) trait Render: Send + 'static {
    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], now: Instant);
}

pub(super) struct Endpoint {
    device: cpal::Device,
    pub config: StreamConfig,
    format: SampleFormat,
}

pub(super) fn prepare(id: &str, frames: Option<u32>) -> Result<Endpoint, String> {
    let mut matches = devices(Direction::Playback)?
        .into_iter()
        .filter(|o| o.id.to_string() == id);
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
    if !(2..=MAX_PAIRS * 2).contains(&usize::from(config.channels))
        || !(8000..=384000).contains(&config.sample_rate)
    {
        return Err(format!(
            "Rindra needs 2–64 channels at 8–384 kHz. Found {} channels at {} Hz.",
            config.channels, config.sample_rate
        ));
    }
    if let Some(n) = frames {
        config.buffer_size = BufferSize::Fixed(n);
    }
    println!("{} · {}", BACKEND.name(), output.name);
    println!(
        "Stream · {} channels · {} Hz · {} · requested buffer {:?}",
        config.channels,
        config.sample_rate,
        format.sample_format(),
        config.buffer_size
    );
    Ok(Endpoint {
        device: output.device,
        config,
        format: format.sample_format(),
    })
}

/// The control function runs outside the callback. Return true to finish.
pub(super) fn start(
    endpoint: Endpoint,
    renderer: impl Render,
    control: impl FnMut(u64) -> Result<bool, String>,
) -> Result<(), String> {
    match endpoint.format {
        SampleFormat::F32 => run::<f32>(&endpoint.device, endpoint.config, renderer, control),
        SampleFormat::I16 => run::<i16>(&endpoint.device, endpoint.config, renderer, control),
        SampleFormat::I24 => run::<cpal::I24>(&endpoint.device, endpoint.config, renderer, control),
        SampleFormat::I32 => run::<i32>(&endpoint.device, endpoint.config, renderer, control),
        other => Err(format!("Unsupported output format {other}.")),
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
    mut renderer: impl Render,
    mut control: impl FnMut(u64) -> Result<bool, String>,
) -> Result<(), String> {
    let status = Arc::new(Status::new());
    let audio = Arc::clone(&status);
    let errors = Arc::clone(&status);
    let channels = usize::from(config.channels);
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let start = Instant::now();
                if !data.len().is_multiple_of(channels) {
                    audio.failed.store(true, Relaxed);
                }
                if audio.failed.load(Relaxed) || audio.closing.load(Relaxed) {
                    data.fill(T::EQUILIBRIUM);
                    return;
                }
                renderer.render(data, start);
                audio.record(
                    (data.len() / channels) as u32,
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
    let mut result = Ok(());
    // A removed PipeWire node can stop producing callbacks without a device
    // error. Watch progress on the control thread, leaving long buffers time.
    let mut last_progress = Instant::now();
    let timeout = last_progress + Duration::from_secs(6);
    let mut previous = 0;
    while !status.failed.load(Relaxed) {
        let frames = status.frames.load(Relaxed);
        match control(frames) {
            Ok(true) => break,
            Err(message) => {
                result = Err(message);
                break;
            }
            Ok(false) => (),
        }
        if frames != previous {
            previous = frames;
            last_progress = Instant::now();
        } else {
            let period = f64::from(status.max.load(Relaxed)) / f64::from(config.sample_rate);
            let stalled = if frames == 0 {
                Instant::now() >= timeout
            } else {
                last_progress.elapsed() >= Duration::from_secs_f64((3.0 * period).max(0.5))
            };
            if stalled {
                result = Err("The selected output stopped responding. Check the device and run rindra outputs. Main stays silent.".into());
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
    } else {
        result?;
        if status.xruns.load(Relaxed) > 0 || status.over_budget.load(Relaxed) > 0 {
            Err("Stream interruptions or late renders detected.".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
