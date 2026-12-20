//! Optional, local console capture. The input stream, its watchdog and
//! retired rings belong to the control side, never the output callback.
mod queue;

use super::{Player, stream::Pair};
use crate::audio::{Direction, devices, stream::MAX_PAIRS};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use queue::{Reader, Status, Writer};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{Arc, atomic::Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Request {
    pub id: String,
    pub pair: Option<Pair>,
}

impl Request {
    fn select(&self, channels: usize) -> Result<usize, String> {
        if channels == 1 && self.pair.is_none() {
            return Ok(0);
        }
        let pair = self.pair.unwrap_or_default();
        if channels > 2 * MAX_PAIRS || pair.first() + 1 >= channels {
            return Err(format!("Cannot use {pair} on a {channels}-channel input."));
        }
        Ok(pair.first())
    }

    fn open(&self, rate: u32, frames: Option<u32>) -> Result<(Input, Reader), String> {
        let mut matches = devices(Direction::Capture)?
            .into_iter()
            .filter(|d| d.id.to_string() == self.id);
        let endpoint = matches
            .next()
            .ok_or("Input unavailable. Run rindra audio-inputs.")?;
        if matches.next().is_some() {
            return Err("More than one audio input has this ID.".into());
        }
        let format = endpoint
            .device
            .default_input_config()
            .map_err(|e| e.to_string())?;
        let mut config = format.config();
        let channels = usize::from(config.channels);
        let first = self.select(channels)?;
        if config.sample_rate != rate {
            return Err(format!(
                "Input is {} Hz. Choose an input at the output rate of {rate} Hz.",
                config.sample_rate
            ));
        }
        if let Some(n) = frames {
            config.buffer_size = BufferSize::Fixed(n);
        }
        let (writer, reader, status) = queue::channel(channels, first);
        let device = &endpoint.device;
        let stream = match format.sample_format() {
            SampleFormat::F32 => capture::<f32>(device, config, writer, &status),
            SampleFormat::I16 => capture::<i16>(device, config, writer, &status),
            SampleFormat::I24 => capture::<cpal::I24>(device, config, writer, &status),
            SampleFormat::I32 => capture::<i32>(device, config, writer, &status),
            other => return Err(format!("Unsupported input format {other}.")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        let source = if channels == 1 {
            "mono".to_owned()
        } else {
            self.pair.unwrap_or_default().to_string()
        };
        Ok((
            Input {
                _stream: stream,
                source,
                status,
                last: Instant::now(),
                previous: 0,
            },
            reader,
        ))
    }
}

fn capture<T: SizedSample>(
    device: &cpal::Device,
    config: StreamConfig,
    mut writer: Writer,
    status: &Arc<Status>,
) -> Result<Stream, String>
where
    f32: FromSample<T>,
{
    let errors = status.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| writer.capture(data),
            move |err| match err.kind() {
                ErrorKind::RealtimeDenied => (),
                ErrorKind::Xrun => {
                    errors.xruns.fetch_add(1, Ordering::Relaxed);
                    errors.reset();
                }
                _ => errors.fail(),
            },
            Some(Duration::from_secs(3)),
        )
        .map_err(|e| e.to_string())
}

struct Input {
    _stream: Stream,
    source: String,
    status: Arc<Status>,
    last: Instant,
    previous: usize,
}

impl Input {
    fn active(&mut self, rate: u32) -> bool {
        // A removed PipeWire source may stop callbacks without an error.
        let frames = self.status.frames.load(Ordering::Acquire);
        let quantum = self.status.quantum.load(Ordering::Relaxed);
        let timeout = if frames == 0 {
            Duration::from_secs(6)
        } else {
            Duration::from_secs_f64((3.0 * quantum as f64 / f64::from(rate)).max(0.5))
        };
        if frames != self.previous {
            self.previous = frames;
            self.last = Instant::now();
        } else if self.last.elapsed() >= timeout {
            self.status.fail();
        }
        !self.status.failed.load(Ordering::Acquire)
    }
}

pub(super) struct Port {
    pending: Consumer<Reader>,
    retired: Producer<Reader>,
    current: Option<Reader>,
    samples: Vec<[f32; 2]>,
}

impl Port {
    pub fn block(&mut self, frames: usize) -> Option<&[[f32; 2]]> {
        if self.retired.slots() > 0
            && let Ok(new) = self.pending.pop()
            && let Some(old) = self.current.replace(new)
        {
            // The sole producer reserved space above. Never free a ring here.
            self.retired.push(old).unwrap();
        }
        let out = &mut self.samples[..frames];
        self.current.as_mut()?.read(out).then_some(out)
    }
}

pub(super) struct Session {
    request: Request,
    rate: u32,
    frames: Option<u32>,
    pending: Producer<Reader>,
    retired: Consumer<Reader>,
    input: Option<Input>,
    opening: Option<JoinHandle<Result<(Input, Reader), String>>>,
}

impl Session {
    pub fn attach(player: &mut Player, request: Request, frames: Option<u32>) -> Self {
        let (pending, rx) = RingBuffer::new(1);
        let (tx, retired) = RingBuffer::new(1);
        player.capture = Some(Port {
            pending: rx,
            retired: tx,
            current: None,
            samples: vec![[0.0; 2]; player.max_frames],
        });
        Self {
            request,
            rate: player.rate,
            frames,
            pending,
            retired,
            input: None,
            opening: None,
        }
    }

    pub fn retry(&mut self) {
        if self.input.is_some() || self.opening.is_some() || self.pending.slots() == 0 {
            eprintln!("Console return is already running or starting.");
            return;
        }
        let request = self.request.clone();
        let (rate, frames) = (self.rate, self.frames);
        match std::thread::Builder::new()
            .name("Rindra capture".into())
            .spawn(move || request.open(rate, frames))
        {
            Ok(job) => self.opening = Some(job),
            Err(e) => self.offline(&e.to_string()),
        }
    }

    fn offline(&self, reason: &str) {
        eprintln!(
            "Console return offline · {} · {reason} Use retry return to reconnect.",
            self.request.id
        );
    }

    pub fn show(&self) {
        let state = match &self.input {
            Some(input) => format!(
                "{} · {} Hz · {} buffer resets · {} input xruns",
                input.source,
                self.rate,
                input.status.gaps.load(Ordering::Relaxed),
                input.status.xruns.load(Ordering::Relaxed)
            ),
            None if self.opening.is_some() => "opening".into(),
            None => "offline".into(),
        };
        println!("Console return · {} · {state}", self.request.id);
    }

    pub fn poll(&mut self) {
        let _ = self.retired.pop();
        if self.opening.as_ref().is_some_and(|job| job.is_finished()) {
            let job = self.opening.take().unwrap();
            match job
                .join()
                .unwrap_or_else(|_| Err("Capture startup failed.".into()))
            {
                Ok((input, reader)) => {
                    self.pending.push(reader).unwrap();
                    self.input = Some(input);
                    self.show();
                }
                Err(error) => self.offline(&error),
            }
        }
        if self
            .input
            .as_mut()
            .is_some_and(|input| !input.active(self.rate))
        {
            self.input = None;
            self.offline("Input lost or stopped responding.");
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(job) = self.opening.take() {
            let _ = job.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::play::{mix::Controller, options::Options, stream::Render};
    use crate::midi;

    #[test]
    fn mono_defaults_to_both_sides_and_explicit_pairs_must_exist() {
        let mut request = Request {
            id: "desk".into(),
            pair: None,
        };
        assert_eq!(request.select(1), Ok(0));
        assert_eq!(request.select(2), Ok(0));
        assert!(request.select(0).is_err());
        assert!(request.select(65).is_err());
        request.pair = Some("2".parse().unwrap());
        assert!(request.select(1).is_err());
        assert!(request.select(3).is_err());
        assert_eq!(request.select(4), Ok(2));
    }

    #[test]
    fn panic_preserves_private_audio_and_retry_discards_the_old_ring() {
        let args: Vec<_> = "kb --bus monitor ears --send return ears 0 --send return monitor -20 \
            --pair 2 ears --pair 1 main --pair 3 monitor --return desk"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        let (_keyboard, reader) = midi::pipe();
        let mut player = Player::new(
            48000,
            vec![reader],
            Arc::default(),
            options.routing.bind(6).unwrap(),
        )
        .unwrap();
        let mut session = Session::attach(&mut player, options.capture.take().unwrap(), None);
        let mut mixer = Controller::attach(&mut player);
        let (mut writer, reader, status) = queue::channel(2, 0);
        session.pending.push(reader).unwrap();
        let mut data = [1.0f32; 24];
        let now = Instant::now();
        player.render(&mut data, now);
        assert_eq!(data, [0.0; 24]);
        for _ in 0..2 {
            writer.capture(&[0.125, -0.0625].repeat(4));
        }
        player.controls.panic.store(true, Ordering::Release);
        player.render(&mut data, now);
        assert_eq!(
            data.as_chunks::<6>().0,
            &[[0., 0., 0.125, -0.0625, 0.0125, -0.00625]; 4]
        );
        mixer
            .command(&mut options, "send return ears mute")
            .unwrap();
        writer.capture(&[0.125, -0.0625].repeat(4));
        player.render(&mut data, now);
        assert_eq!(data[18..], [0., 0., 0., 0., 0.0125, -0.00625]);
        status.fail();
        player.render(&mut data, now);
        assert_eq!(data, [0.0; 24]);
        // Stale callbacks cannot reach the new stream, even with queued audio.
        let (mut new, replacement, _) = queue::channel(1, 0);
        session.pending.push(replacement).unwrap();
        new.capture(&[-0.125; 4]);
        player.render(&mut data, now);
        assert_eq!(data, [0.0; 24]);
        assert!(session.retired.pop().is_ok());
        new.capture(&[-0.125; 4]);
        player.render(&mut data, now);
        assert_eq!(
            data.as_chunks::<6>().0,
            &[[0., 0., 0., 0., -0.0125, -0.0125]; 4]
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod performance;
