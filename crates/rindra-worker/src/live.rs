//! The plugin stays on the worker's main thread. A separate pipe reader
//! observes shutdown even if the application closes without sending a command.
use rindra_core::{Message, Output};
use rindra_protocol::{self as wire, Reply};
use rindra_transport::{MAX_FRAMES, Worker};
use std::io::{self, Read};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use vst3_host::{
    BusAudioBuffers, BusDirection, MidiChannel, MidiController, MidiEvent, Plugin, Vst3Host,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PEDAL: MidiController = MidiController::Midi1(64);

struct Instrument {
    plugin: Plugin,
    buffers: BusAudioBuffers,
    main: usize,
    pedal: bool,
    triggered: bool,
}

impl Instrument {
    fn load(path: &Path, id: &str, rate: u32, frames: u32) -> Result<Self> {
        if !wire::valid_id(id)
            || !(8000..=384000).contains(&rate)
            || !(1..=MAX_FRAMES).contains(&(frames as usize))
        {
            return Err("Invalid instrument configuration.".into());
        }
        let mut host = Vst3Host::builder()
            .sample_rate(f64::from(rate))
            .block_size(frames as usize)
            .build()?;
        let mut plugin = host.load_plugin_class(path, id)?;
        let info = plugin.info();
        if !info.uid.eq_ignore_ascii_case(id) || !info.has_midi_input {
            return Err("The selected class is missing or has no MIDI input.".into());
        }
        let layout = plugin.audio_bus_layout()?;
        crate::probe::channel_count(&layout.inputs)?;
        crate::probe::channel_count(&layout.outputs)?;
        let main = layout
            .outputs
            .iter()
            .position(|b| b.active && b.channel_count > 0)
            .ok_or("No active instrument output.")?;
        let pedal = plugin
            .midi_controller_assignments(BusDirection::Input)?
            .iter()
            .any(|a| a.bus == 0 && a.channel == MidiChannel::Ch1 && a.controller == PEDAL);
        let mut buffers = plugin.create_bus_audio_buffers(frames as usize)?;
        plugin.start_processing()?;
        plugin.process_bus_audio(&mut buffers)?;
        Ok(Self {
            plugin,
            buffers,
            main,
            pedal,
            triggered: false,
        })
    }

    fn render(&mut self, events: &[Output], output: &mut [[f32; 2]]) -> Result<()> {
        let n = output.len();
        for bus in self
            .buffers
            .inputs
            .iter_mut()
            .chain(&mut self.buffers.outputs)
        {
            for samples in &mut bus.channels {
                // The full maximum was allocated when the plugin was loaded.
                samples.resize(n, 0.0);
                samples.fill(0.0);
            }
        }
        self.buffers.block_size = n;
        for &event in events {
            let channel =
                MidiChannel::from_index(event.channel - 1).ok_or("Invalid MIDI channel")?;
            let offset = event.offset as i32;
            match event.message {
                Message::NoteOn { key, velocity } => {
                    self.plugin.send_midi_event_at(
                        MidiEvent::NoteOn {
                            channel,
                            note: key,
                            velocity,
                        },
                        offset,
                    )?;
                    self.triggered = true;
                }
                Message::NoteOff { key, velocity } => self.plugin.send_midi_event_at(
                    MidiEvent::NoteOff {
                        channel,
                        note: key,
                        velocity,
                    },
                    offset,
                )?,
                Message::Sustain(value) => self.plugin.send_midi_controller_at(
                    0,
                    channel,
                    PEDAL,
                    f64::from(value) / 127.0,
                    offset,
                )?,
            }
        }
        self.plugin.process_bus_audio(&mut self.buffers)?;
        let channels = &self.buffers.outputs[self.main].channels;
        let right = if channels.len() > 1 { 1 } else { 0 };
        for (i, frame) in output.iter_mut().enumerate() {
            let pair = [channels[0][i], channels[right][i]];
            if !pair.iter().all(|s| s.is_finite()) {
                return Err("Non-finite VST3 output.".into());
            }
            if self.triggered {
                *frame = pair;
            }
        }
        Ok(())
    }
}

pub fn run(
    path: &Path,
    id: &str,
    address: &str,
    rate: u32,
    frames: u32,
    instrument: u32,
) -> io::Result<()> {
    let setup = || -> Result<_> {
        let ring = Worker::open(address)?;
        Ok((ring, Instrument::load(path, id, rate, frames)?))
    };
    let (mut ring, mut synth) = match setup() {
        Ok(pair) => pair,
        Err(e) => return wire::send(io::stdout().lock(), &Reply::Failed(e.to_string())),
    };
    let closed = Arc::new(AtomicBool::new(false));
    let done = closed.clone();
    std::thread::Builder::new()
        .name("Rindra lifetime".into())
        .spawn(move || {
            let _ = io::stdin().read_exact(&mut [0]);
            done.store(true, Ordering::Release);
        })?;
    wire::send(
        io::stdout().lock(),
        &Reply::Ready {
            id: id.to_owned(),
            channels: synth.buffers.outputs[synth.main].channels.len() as u32,
            latency_samples: synth.plugin.latency_samples(),
            pedal: synth.pedal,
        },
    )?;
    let mut generation = 0;
    let mut next = 0;
    while !closed.load(Ordering::Acquire) {
        ring.step(|ticket, events, output| {
            if ticket.instrument != instrument as usize
                || ticket.frames > frames
                || ticket.start != next
                || ticket.generation < generation
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            next = next
                .checked_add(u64::from(ticket.frames))
                .ok_or(io::ErrorKind::InvalidData)?;
            if ticket.generation != generation {
                // Panic replaces all voice and pedal state, including plugins
                // that ignore All Notes Off. Old audio is rejected by the host.
                synth
                    .plugin
                    .stop_processing()
                    .map_err(|e| io::Error::other(e.to_string()))?;
                synth = Instrument::load(path, id, rate, frames)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                generation = ticket.generation;
            }
            synth
                .render(events, output)
                .map_err(|e| io::Error::other(e.to_string()))
        })?;
    }
    synth
        .plugin
        .stop_processing()
        .map_err(|e| io::Error::other(e.to_string()))
}
