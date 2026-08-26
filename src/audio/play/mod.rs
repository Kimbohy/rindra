//! Live keyboard preview, one independent test instrument per MIDI port.
mod synth;

use super::stream::{self, Render};
use crate::midi::{self, Inputs, Reader};
use cpal::{FromSample, SizedSample};
use rindra_core::{
    AudioBlock, Command, Connection, Engine, Layer, Limits, Scene, Source, Ticket, Timed,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};
use std::time::Instant;
use synth::Synth;

const MAX_FRAMES: usize = 8192;

#[derive(Default)]
struct Controls {
    panic: AtomicBool,
    quit: AtomicBool,
    transpose: AtomicI8,
    failed: AtomicBool,
}

impl Controls {
    fn listen(self: Arc<Self>) {
        for line in std::io::stdin().lines() {
            let Ok(line) = line else { break };
            match line.trim() {
                "quit" | "q" => break,
                "panic" | "p" => self.panic.store(true, Ordering::Release),
                cmd => match cmd
                    .strip_prefix("transpose ")
                    .and_then(|s| s.trim().parse().ok())
                {
                    Some(shift @ -48..=48) => self.transpose.store(shift, Ordering::Release),
                    _ => eprintln!("Use panic, transpose -48 to 48, or quit."),
                },
            }
        }
        self.quit.store(true, Ordering::Release);
    }
}

pub fn play(id: &str, args: &[String]) -> Result<(), String> {
    let (ids, frames) = match args {
        [ids @ .., flag, value] if flag == "--frames" => match value.parse::<u32>() {
            Ok(n @ 1..=8192) => (ids, Some(n)),
            _ => return Err("Expected --frames followed by 1 to 8192 frames.".into()),
        },
        _ => (args, None),
    };
    if ids.is_empty() || ids.iter().any(|id| id.starts_with("--")) {
        return Err("Use rindra play OUTPUT INPUT [INPUT ...] [--frames N].".into());
    }
    let endpoint = stream::prepare(id, frames)?;
    let (mut inputs, readers) = Inputs::open(ids)?;
    let controls = Arc::new(Controls::default());
    let player = Player::new(endpoint.config.sample_rate, readers, controls.clone())?;
    let console = controls.clone();
    std::thread::Builder::new()
        .name("Rindra console".into())
        .spawn(move || console.listen())
        .map_err(|e| e.to_string())?;
    println!("Sine instrument · type panic, transpose N or quit and press Enter");
    stream::start(endpoint, player, |_| {
        if controls.failed.load(Ordering::Acquire) {
            return Err("Live render failed or buffer exceeded 8192 frames. Main stopped.".into());
        }
        inputs.poll()?;
        Ok(controls.quit.load(Ordering::Acquire))
    })
}

struct Instrument {
    reader: Reader,
    connection: Connection,
    synth: Synth,
    samples: Vec<[f32; 2]>,
    ticket: Option<Ticket>,
    remaining: usize,
}

struct Player {
    rate: u32,
    controls: Arc<Controls>,
    engine: Engine,
    instruments: Vec<Instrument>,
    events: Vec<Timed>,
    main: Vec<[f32; 2]>,
    discard_through: Option<Instant>,
}

impl Player {
    fn new(rate: u32, readers: Vec<Reader>, controls: Arc<Controls>) -> Result<Self, String> {
        let count = readers.len();
        let layers = (0..count)
            .flat_map(|input| {
                (1..=16).map(move |channel| Layer::new(Source { input, channel }, input))
            })
            .collect();
        let mut engine = Engine::new(count, count, vec![Scene { layers }], Limits::default())?;
        let mut instruments = Vec::with_capacity(count);
        for (input, reader) in readers.into_iter().enumerate() {
            instruments.push(Instrument {
                reader,
                connection: engine.connect(input).ok_or("Cannot assign keyboard")?,
                synth: Synth::new(rate),
                samples: vec![[0.0; 2]; MAX_FRAMES],
                ticket: None,
                remaining: 0,
            });
        }
        Ok(Self {
            rate,
            controls,
            engine,
            instruments,
            events: Vec::with_capacity(1 + count * (midi::CAPACITY + 1)),
            main: vec![[0.0; 2]; MAX_FRAMES],
            discard_through: None,
        })
    }

    fn collect(&mut self, now: Instant, frames: usize) {
        let start = self.engine.sample();
        self.events.clear();
        if self.controls.panic.swap(false, Ordering::AcqRel) {
            self.engine.panic();
            self.discard_through = Some(now);
            for instrument in &mut self.instruments {
                instrument.synth.reset();
            }
        }
        let shift = self.controls.transpose.load(Ordering::Acquire);
        if shift != self.engine.transpose() {
            self.events.push(Timed {
                sample: start,
                command: Command::Transpose(shift),
            });
        }
        for instrument in &mut self.instruments {
            instrument.remaining = 0;
            if !self.engine.is_connected(instrument.connection) {
                continue;
            }
            if instrument.reader.lost() {
                self.events.push(Timed {
                    sample: start,
                    command: Command::Disconnect(instrument.connection),
                });
            } else {
                // Snapshot the work budget even if the producer keeps writing.
                instrument.remaining = instrument.reader.queue.slots();
            }
        }
        // Earliest arrival first. min_by_key prefers the first input on ties.
        // Preserve spacing within the last block and play older events immediately.
        while let Some(input) = self
            .instruments
            .iter_mut()
            .filter(|i| i.remaining > 0 && i.reader.queue.peek().is_ok_and(|e| e.at <= now))
            .min_by_key(|i| i.reader.queue.peek().unwrap().at)
        {
            let event = input.reader.queue.pop().unwrap();
            input.remaining -= 1;
            if self
                .discard_through
                .is_some_and(|cutoff| event.at <= cutoff)
            {
                continue;
            }
            let age =
                now.duration_since(event.at).as_nanos() * u128::from(self.rate) / 1_000_000_000;
            let offset = (frames as u128 - 1).saturating_sub(age);
            self.events.push(Timed {
                sample: start + offset as u64,
                command: input.connection.midi(event.channel, event.message),
            });
        }
    }

    fn block(&mut self, now: Instant, frames: usize) -> Result<(), &'static str> {
        let start = self.engine.sample();
        self.collect(now, frames);
        self.engine.process(frames as u32, &self.events)?;
        for (index, instrument) in self.instruments.iter_mut().enumerate() {
            instrument.ticket = self.engine.ticket(index);
            if !self.engine.is_connected(instrument.connection) || instrument.ticket.is_none() {
                // Never let lost keys or a full event queue leave a voice sounding.
                instrument.reader.stop();
                instrument.synth.reset();
                instrument.samples[..frames].fill([0.0; 2]);
            } else {
                instrument
                    .synth
                    .render(self.engine.events(index), &mut instrument.samples[..frames]);
            }
        }
        let blocks = self.instruments.iter().filter_map(|i| {
            Some(AudioBlock {
                ticket: i.ticket?,
                samples: &i.samples[..frames],
            })
        });
        self.engine
            .mix_iter(start, blocks, &mut self.main[..frames]);
        Ok(())
    }
}

impl Render for Player {
    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], now: Instant) {
        let frames = data.len() / 2;
        if data.is_empty() {
            return;
        }
        if frames > MAX_FRAMES
            || !data.len().is_multiple_of(2)
            || self.controls.failed.load(Ordering::Acquire)
            || self.block(now, frames).is_err()
        {
            data.fill(T::EQUILIBRIUM);
            self.controls.failed.store(true, Ordering::Release);
            return;
        }
        for (out, sample) in data.as_chunks_mut::<2>().0.iter_mut().zip(&self.main) {
            for (value, &amplitude) in out.iter_mut().zip(sample) {
                *value = T::from_sample(amplitude.clamp(-0.25, 0.25));
            }
        }
    }
}

#[cfg(test)]
mod tests;
