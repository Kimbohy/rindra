//! Route each input to one or more independent instruments.
mod capture;
#[cfg(target_os = "linux")]
mod inspect;
mod meters;
mod mix;
mod options;
mod rack;
mod recovery;
mod response;
mod sustain;
mod synth;

use super::stream::{self, Render};
use crate::midi::{self, Inputs, Reader};
use crate::plugins::live::{Catalog, Process, Remote};
use cpal::{FromSample, SizedSample};
use rindra_core::{
    AudioBlock, Bus, BusOutput, Command, Connection, Engine, Layer, Limits, Scene, Source, Ticket,
    Timed, Transpose, Velocity,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;
use synth::Synth;

use rindra_transport::MAX_FRAMES;

const OUTPUT_LIMIT: f32 = 0.25;

#[derive(Default)]
struct Controls {
    panic: midi::Panic,
    quit: AtomicBool,
    #[cfg(target_os = "linux")]
    stop_inspection: AtomicBool,
    transpose: AtomicI8,
    failed: AtomicBool,
}

enum Action {
    Meters,
    Status,
    Mixer(String, u64),
    Transpose(i8),
    Save(PathBuf),
    Retry(usize),
    RetryReturn,
}

impl Controls {
    fn with_midi(midi: &mix::MidiControls) -> Arc<Self> {
        Arc::new(Self {
            panic: midi.panic().clone(),
            ..Self::default()
        })
    }

    fn listen(self: Arc<Self>, actions: mpsc::SyncSender<Action>) {
        for line in std::io::stdin().lines() {
            let Ok(line) = line else { break };
            match line.trim() {
                "quit" | "q" => break,
                "panic" | "p" => self.panic.trigger(),
                #[cfg(target_os = "linux")]
                "inspect off" => self.stop_inspection.store(true, Ordering::Release),
                cmd @ ("meters" | "status") => {
                    let action = if cmd == "meters" {
                        Action::Meters
                    } else {
                        Action::Status
                    };
                    if actions.try_send(action).is_err() {
                        eprintln!("Busy. Try {cmd} again.");
                    }
                }
                cmd if matches!(
                    cmd.split_whitespace().next(),
                    Some("mix" | "master" | "send" | "learn" | "scene" | "scenes")
                ) =>
                {
                    if actions
                        .try_send(Action::Mixer(cmd.into(), self.panic.generation()))
                        .is_err()
                    {
                        eprintln!("Busy. Mixer command skipped, try again.");
                    }
                }
                "retry return" => {
                    if actions.try_send(Action::RetryReturn).is_err() {
                        eprintln!("Busy. Try again.");
                    }
                }
                cmd if cmd.starts_with("retry ") => match cmd[6..].trim().parse() {
                    Ok(number) => {
                        if actions.try_send(Action::Retry(number)).is_err() {
                            eprintln!("Busy. Try again.");
                        }
                    }
                    Err(_) => eprintln!("Choose an instrument number with retry N."),
                },
                cmd if cmd.starts_with("save ") => {
                    if actions
                        .try_send(Action::Save(cmd[5..].trim().into()))
                        .is_err()
                    {
                        eprintln!("Busy. Try saving again.");
                    }
                }
                cmd => match cmd
                    .strip_prefix("transpose ")
                    .and_then(|s| options::semitones(s.trim()))
                {
                    Some(shift) => {
                        if actions.try_send(Action::Transpose(shift)).is_err() {
                            eprintln!("Busy. Transpose skipped, try again.");
                        }
                    }
                    _ => eprintln!(
                        "Use scenes, scene N, mix, meters, status, learn N [FROM_DB TO_DB], learn scene next|previous|N, learn panic, send SOURCE BUS VALUE, master BUS VALUE, panic, transpose N, save FILE.rindra, retry N, retry return or quit."
                    ),
                },
            }
        }
        self.quit.store(true, Ordering::Release);
    }
}

pub fn play(id: &str, args: &[String]) -> Result<(), String> {
    let mut options = options::Options::parse(args)?;
    let endpoint = stream::prepare(id, options.frames)?;
    let playback = options
        .routing
        .bind(usize::from(endpoint.config.channels))?;
    options.mix.show(&options.routing);
    options.mix.show_scenes(&options.routing);
    let rate = endpoint.config.sample_rate;
    let mut processes = Vec::new();
    let mut layers = Vec::new();
    if !options.layers.is_empty() {
        let delay = options.frames.unwrap();
        println!("VST3 worker delay · {delay} frames at {rate} Hz");
        let catalog = options
            .layers
            .iter()
            .any(|s| s.plugin.snapshot.is_some())
            .then(|| Catalog::scan_until(&options.roots, || false));
        for (index, spec) in options.layers.iter_mut().enumerate() {
            let mut start = || {
                if let (Some(catalog), Some(state)) = (&catalog, &spec.plugin.snapshot) {
                    spec.plugin.path = catalog.resolve(&state.class)?;
                }
                Process::load(&mut spec.plugin, index, rate, delay)
            };
            let remote = match start() {
                Ok((process, remote)) => {
                    processes.push(Some(process));
                    Some(Box::new(remote))
                }
                Err(e) => {
                    eprintln!("Instrument {} offline · {e}", index + 1);
                    processes.push(None);
                    None
                }
            };
            println!(
                "  Input {} · keys {}–{} · velocity {}–{} · {} · transpose {} · pedal {}",
                spec.input + 1,
                spec.keys[0],
                spec.keys[1],
                spec.velocity[0],
                spec.velocity[1],
                spec.response,
                spec.transpose_setting(),
                spec.sustain
            );
            layers.push(Instrument::plugin(spec, remote));
        }
        if catalog.is_none() && processes.iter().all(Option::is_none) {
            return Err("No VST3 instrument could start. Main stays silent.".into());
        }
    }
    let (mut inputs, readers) = Inputs::open_with(options.ids, |index, writer| {
        options.midi_controls.connect(index, writer, &options.mix);
    })?;
    options.midi_controls.show(&options.mix);
    let controls = Controls::with_midi(&options.midi_controls);
    let mut player = if layers.is_empty() {
        Player::new(rate, readers, controls.clone(), playback)?
    } else {
        Player::prepare(
            rate,
            readers,
            controls.clone(),
            layers,
            options.frames.unwrap() as usize,
            playback,
        )?
    };
    if player.ready_mask() & player.opening_mask == 0 {
        eprintln!("Scene 1 unavailable · choose another scene or retry an instrument.");
    }
    let mut capture = options
        .capture
        .take()
        .map(|request| capture::Session::attach(&mut player, request, options.frames));
    if let Some(session) = &mut capture {
        session.retry();
    }
    let show_capture = |session: &Option<capture::Session>| match session {
        Some(session) => session.show(),
        None => println!("Console return · off"),
    };
    show_capture(&capture);
    let mut recovery = recovery::Recovery::attach(&mut player);
    let mut faders = mix::Controller::attach(&mut player);
    let mut meters = meters::Meters::attach(&mut player);
    #[cfg(target_os = "linux")]
    let mut inspection = inspect::Inspection::start(options.inspect);
    let (actions, commands) = mpsc::sync_channel(8);
    let mut writer = rack::Writer::default();
    let console = controls.clone();
    std::thread::Builder::new()
        .name("Rindra console".into())
        .spawn(move || console.listen(actions))
        .map_err(|e| e.to_string())?;
    let label = if processes.is_empty() {
        "Sine instrument"
    } else {
        "VST3 instruments · save FILE.rindra · retry N"
    };
    println!(
        "{label} · type scenes, scene N, mix, meters, status, learn N [FROM_DB TO_DB], learn scene next|previous|N, learn panic, send SOURCE BUS VALUE, master BUS VALUE, panic, transpose N or quit"
    );
    stream::start(endpoint, player, |_| {
        if controls.failed.load(Ordering::Acquire) {
            return Err("Live render failed or callback exceeded the prepared size. Try a larger --frames value.".into());
        }
        inputs.poll()?;
        meters.poll(Instant::now());
        faders.poll(&mut options);
        // Keep the saved levels stable between a recall request and its reply.
        if !faders.switching() {
            writer.poll(&mut options.mix);
        }
        if let Some(session) = &mut capture {
            session.poll();
        }
        recovery.poll(&mut options, &mut processes);
        let quit = controls.quit.load(Ordering::Acquire);
        #[cfg(target_os = "linux")]
        if controls.stop_inspection.swap(false, Ordering::AcqRel) {
            inspection = None;
            println!("Inspection off");
        }
        while !faders.switching()
            && let Ok(action) = commands.try_recv()
        {
            match action {
                Action::Meters => println!("{}", meters.report(&options, Instant::now())),
                Action::Status => {
                    match serde_json::to_string(&meters.status(&options, Instant::now())) {
                        Ok(snapshot) => println!("{snapshot}"),
                        Err(error) => eprintln!("Cannot encode status · {error}"),
                    }
                }
                Action::Transpose(shift) => controls.transpose.store(shift, Ordering::Release),
                Action::RetryReturn => match &mut capture {
                    Some(session) => session.retry(),
                    None => eprintln!("Capture is off. Choose --return AUDIO_ID at startup."),
                },
                Action::Mixer(cmd, generation) => {
                    if cmd == "mix" {
                        show_capture(&capture);
                    }
                    if let Err(error) = faders.command_at(&mut options, &cmd, generation) {
                        eprintln!("{error}");
                    }
                }
                Action::Retry(number) => {
                    if let Err(e) = recovery.retry(number, &options, &processes, rate) {
                        eprintln!("{e}");
                    }
                }
                Action::Save(path) => writer.start(path, &options.layers, &options.mix),
            }
        }
        #[cfg(target_os = "linux")]
        if !quit
            && !faders.switching()
            && let Some(server) = &mut inspection
        {
            let now = Instant::now();
            server.poll(now, || meters.status(&options, now));
        }
        Ok(quit && !faders.switching())
    })
}

struct Keyboard {
    reader: Reader,
    connection: Connection,
    remaining: usize,
}

enum Sound {
    Sine(Box<Synth>),
    Plugin(Option<Box<Remote>>),
}

struct Instrument {
    input: usize,
    sound: Sound,
    keys: [u8; 2],
    velocity: Velocity,
    transpose: Transpose,
    sustain: sustain::Sustain,
    samples: Vec<[f32; 2]>,
    ticket: Option<Ticket>,
}

impl Instrument {
    fn plugin(spec: &options::Spec, remote: Option<Box<Remote>>) -> Self {
        Self {
            keys: spec.keys,
            transpose: spec.transpose,
            sustain: spec.sustain,
            ..Self::new(spec.input, Sound::Plugin(remote), spec.mapping())
        }
    }

    fn new(input: usize, sound: Sound, velocity: Velocity) -> Self {
        Self {
            input,
            sound,
            keys: options::Spec::ALL_KEYS,
            velocity,
            transpose: Transpose::Global,
            sustain: sustain::Sustain::default(),
            samples: vec![[0.0; 2]; MAX_FRAMES],
            ticket: None,
        }
    }
}

struct Feed {
    pair: stream::Pair,
    bus: Bus,
    samples: Vec<[f32; 2]>,
}

struct Player {
    rate: u32,
    controls: Arc<Controls>,
    engine: Engine,
    opening_mask: u16,
    keyboards: Vec<Keyboard>,
    max_frames: usize,
    instruments: Vec<Instrument>,
    events: Vec<Timed>,
    channels: usize,
    feeds: Vec<Feed>,
    last_panic: u64,
    discard_through: Option<Instant>,
    recovery: Option<recovery::Port>,
    faders: Option<mix::Port>,
    meters: Option<meters::Port>,
    capture: Option<capture::Port>,
}

impl Player {
    fn new(
        rate: u32,
        readers: Vec<Reader>,
        controls: Arc<Controls>,
        playback: mix::Playback<'_>,
    ) -> Result<Self, String> {
        let instruments = (0..readers.len())
            .map(|input| {
                Instrument::new(
                    input,
                    Sound::Sine(Box::new(Synth::new(rate))),
                    Velocity::default(),
                )
            })
            .collect();
        Self::prepare(rate, readers, controls, instruments, MAX_FRAMES, playback)
    }

    fn prepare(
        rate: u32,
        readers: Vec<Reader>,
        controls: Arc<Controls>,
        instruments: Vec<Instrument>,
        max_frames: usize,
        playback: mix::Playback<'_>,
    ) -> Result<Self, String> {
        let count = readers.len();
        let mut layers = Vec::new();
        for (index, instrument) in instruments.iter().enumerate() {
            for channel in 1..=16 {
                let mut layer = Layer::new(
                    Source {
                        input: instrument.input,
                        channel,
                    },
                    index,
                );
                layer.keys = instrument.keys[0]..=instrument.keys[1];
                layer.velocity = instrument.velocity.clone();
                layer.transpose = instrument.transpose;
                layer.pedal = instrument.sustain.route(layer.source);
                layers.push(layer);
            }
        }
        controls
            .transpose
            .store(playback.routing.opening_transpose, Ordering::Release);
        let scene_masks = &playback.routing.scene_masks;
        let scenes = scene_masks
            .iter()
            .map(|mask| Scene {
                layers: layers
                    .iter()
                    .filter(|layer| mask & (1 << layer.instrument) != 0)
                    .cloned()
                    .collect(),
            })
            .collect();
        let mut engine = Engine::new(count, instruments.len(), scenes, Limits::default())?;
        playback.routing.prepare(&mut engine, max_frames)?;
        let feeds = playback
            .routing
            .outputs
            .iter()
            .map(|output| Feed {
                pair: output.pair,
                bus: output.bus,
                samples: vec![[0.0; 2]; max_frames],
            })
            .collect();
        let mut keyboards = Vec::with_capacity(count);
        for (input, reader) in readers.into_iter().enumerate() {
            keyboards.push(Keyboard {
                reader,
                connection: engine.connect(input).ok_or("Cannot assign keyboard")?,
                remaining: 0,
            });
        }
        Ok(Self {
            keyboards,
            max_frames,
            rate,
            controls,
            engine,
            opening_mask: scene_masks[0],
            instruments,
            events: Vec::with_capacity(2 + count * (midi::CAPACITY + 1)),
            channels: playback.channels,
            feeds,
            last_panic: 0,
            discard_through: None,
            recovery: None,
            faders: None,
            meters: None,
            capture: None,
        })
    }

    // Check worker and keyboard health at the boundary, including a failure
    // since the last render. Retire each unavailable destination only once.
    fn ready_mask(&mut self) -> u16 {
        let mut mask = 0;
        for (index, instrument) in self.instruments.iter().enumerate() {
            if !self.engine.is_enabled(index) {
                continue;
            }
            let keyboard = &self.keyboards[instrument.input];
            let ready = match &instrument.sound {
                Sound::Sine(_) => true,
                Sound::Plugin(remote) => remote.as_ref().is_some_and(|r| r.active()),
            };
            if ready && !keyboard.reader.lost() && self.engine.is_connected(keyboard.connection) {
                mask |= 1 << index;
            } else {
                self.engine.stop(index);
            }
        }
        mask
    }

    fn collect(&mut self, now: Instant, frames: usize, scene: Option<&mix::Recall>) -> (u16, i8) {
        let start = self.engine.sample();
        self.events.clear();
        let mut ready = 0;
        let previous_transpose = self.controls.transpose.load(Ordering::Acquire);
        let mut shift = previous_transpose;
        if scene.is_some() || self.engine.scene().is_none() {
            ready = self.ready_mask();
            // Keep the core's initial selection if the very first callback
            // gets a request for a scene with no playable instruments.
            let request = scene
                .filter(|r| {
                    r.button_input
                        .is_none_or(|i| !self.keyboards[i].reader.lost())
                })
                .filter(|r| ready & r.mask != 0 || self.engine.scene().is_some());
            let opening =
                start != 0 && self.engine.scene().is_none() && ready & self.opening_mask != 0;
            if let Some(index) = request.map(|r| r.index).or(opening.then_some(0)) {
                self.events.push(Timed {
                    sample: start,
                    command: Command::Scene(index),
                });
                if let Some(recall) = request.filter(|r| ready & r.mask != 0) {
                    shift = recall.transpose;
                    self.controls.transpose.store(shift, Ordering::Release);
                }
            }
        }
        if shift != self.engine.transpose() {
            self.events.push(Timed {
                sample: start,
                command: Command::Transpose(shift),
            });
        }
        for keyboard in &mut self.keyboards {
            keyboard.remaining = 0;
            if !self.engine.is_connected(keyboard.connection) {
                continue;
            }
            if keyboard.reader.lost() {
                self.events.push(Timed {
                    sample: start,
                    command: Command::Disconnect(keyboard.connection),
                });
            } else {
                // Snapshot the work budget even if the producer keeps writing.
                keyboard.remaining = keyboard.reader.queue.slots();
            }
        }
        // Earliest arrival first. min_by_key prefers the first input on ties.
        // Preserve spacing within the last block and play older events immediately.
        while let Some(input) = self
            .keyboards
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
        (ready, previous_transpose)
    }

    fn block(&mut self, now: Instant, frames: usize) -> Result<(), &'static str> {
        let start = self.engine.sample();
        let recall = match &mut self.faders {
            Some(faders) => faders.apply(&mut self.engine)?,
            None => None,
        };
        let generation = self.controls.panic.generation();
        if generation != self.last_panic {
            self.last_panic = generation;
            self.engine.panic();
            self.discard_through = Some(now);
            for instrument in &mut self.instruments {
                if let Sound::Sine(synth) = &mut instrument.sound {
                    synth.reset();
                }
            }
        }
        // Take the request before sampling Panic so a simultaneous reset
        // can reject an unplayed scene without recalling its pitch or levels.
        let current = recall.as_ref().filter(|r| r.panic_generation == generation);
        let (ready, previous_transpose) = self.collect(now, frames, current);
        self.engine.process(frames as u32, &self.events)?;
        if let (Some(port), Some(recall)) = (&mut self.faders, recall) {
            if recall.panic_generation != generation {
                port.cancel(recall)?;
            } else {
                port.finish(recall, ready, previous_transpose, &mut self.engine)?;
            }
        }
        // A pedal, fader or button input may have no instrument of its own.
        for keyboard in &self.keyboards {
            if !self.engine.is_connected(keyboard.connection) {
                keyboard.reader.stop();
            }
        }
        for (index, instrument) in self.instruments.iter_mut().enumerate() {
            let connected = self
                .engine
                .is_connected(self.keyboards[instrument.input].connection);
            let ticket = self.engine.ticket(index);
            let samples = &mut instrument.samples[..frames];
            let events = self.engine.events(index);
            let ready = match (&mut instrument.sound, ticket) {
                (Sound::Sine(synth), Some(_)) if connected => {
                    synth.render(events, samples);
                    true
                }
                (Sound::Plugin(Some(remote)), Some(t)) if connected => {
                    remote.render(t, events, samples)
                }
                (Sound::Plugin(None), _) => false,
                (Sound::Plugin(Some(remote)), _) => {
                    remote.stop();
                    false
                }
                (Sound::Sine(synth), _) => {
                    synth.reset();
                    false
                }
            };
            instrument.ticket = if ready {
                ticket
            } else {
                if ticket.is_some() {
                    self.engine.stop(index);
                }
                None
            };
        }
        let blocks = self.instruments.iter().filter_map(|i| {
            Some(AudioBlock {
                ticket: i.ticket?,
                samples: &i.samples[..frames],
            })
        });
        // Borrow only the active prefix of each prepared buffer. Keep the
        // view descriptors on the stack even for variable callback lengths.
        let mut outputs: [_; stream::MAX_PAIRS] = std::array::from_fn(|_| BusOutput {
            bus: None,
            samples: &mut [],
        });
        let outputs = &mut outputs[..self.feeds.len()];
        for (out, feed) in outputs.iter_mut().zip(&mut self.feeds) {
            out.bus = Some(feed.bus);
            out.samples = &mut feed.samples[..frames];
        }
        let console = self.capture.as_mut().and_then(|port| port.block(frames));
        self.engine
            .mix_outputs(start, blocks, frames, console, outputs)?;
        self.publish_meters(now, frames);
        self.apply_replacement();
        Ok(())
    }
}

impl Render for Player {
    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], now: Instant) {
        let frames = data.len() / self.channels;
        if data.is_empty() {
            return;
        }
        if frames > self.max_frames
            || !data.len().is_multiple_of(self.channels)
            || self.controls.failed.load(Ordering::Acquire)
            || self.block(now, frames).is_err()
        {
            data.fill(T::EQUILIBRIUM);
            self.controls.failed.store(true, Ordering::Release);
            return;
        }
        // Silence unassigned pairs and any odd trailing channel on every call.
        data.fill(T::EQUILIBRIUM);
        for feed in &self.feeds {
            let left = feed.pair.first();
            for (out, &[l, r]) in data.chunks_exact_mut(self.channels).zip(&feed.samples) {
                out[left] = T::from_sample(l.clamp(-OUTPUT_LIMIT, OUTPUT_LIMIT));
                out[left + 1] = T::from_sample(r.clamp(-OUTPUT_LIMIT, OUTPUT_LIMIT));
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "linux"))]
mod performance;
