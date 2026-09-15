//! The plugin stays on the worker's main thread. A separate pipe reader
//! observes shutdown even if the application closes without sending a command.
use rindra_core::{Message, Output};
use rindra_protocol::{self as wire, Capture, Patch, Reply};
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
    fn load(
        path: &Path,
        id: &str,
        rate: u32,
        frames: u32,
        patch: &Patch,
        state: Option<&[u8]>,
    ) -> Result<Self> {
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
        if let Some(bytes) = state {
            plugin.load_state(bytes)?;
        } else if let Patch::Preset(file) = patch {
            if std::fs::metadata(file)?.len() > wire::MAX_STATE as u64 {
                return Err("Preset exceeds 16 MiB.".into());
            }
            plugin.load_vstpreset(file)?;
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
    patch: Patch,
) -> io::Result<()> {
    let mut state = if patch == Patch::Restore {
        Some(wire::receive_state(io::stdin().lock())?)
    } else {
        None
    };
    let setup = || -> Result<_> {
        let ring = Worker::open(address)?;
        Ok((
            ring,
            Instrument::load(path, id, rate, frames, &patch, state.as_deref())?,
        ))
    };
    let (mut ring, mut synth) = match setup() {
        Ok(pair) => pair,
        Err(e) => return wire::send(io::stdout().lock(), &Reply::Failed(e.to_string())),
    };
    // The preview has no live patch editor. Freeze the configured patch
    // before accepting MIDI so a saved rack never includes a held pedal.
    let capture = if state.is_some() {
        Capture::Restored
    } else {
        match synth.plugin.save_state() {
            Ok(bytes) if (1..=wire::MAX_STATE).contains(&bytes.len()) => {
                state = Some(bytes);
                Capture::Saved
            }
            Ok(_) => Capture::Unavailable("Empty or oversized state".into()),
            Err(e) => Capture::Unavailable(e.to_string()),
        }
    };
    let send_bytes = capture == Capture::Saved;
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
            capture,
        },
    )?;
    if send_bytes {
        wire::send_state(io::stdout().lock(), state.as_ref().unwrap())?;
    }
    // A replacement joins an existing timeline with a new generation.
    let mut generation = None;
    let mut next = None;
    while !closed.load(Ordering::Acquire) {
        ring.step(|ticket, events, output| {
            if ticket.instrument != instrument as usize
                || ticket.frames > frames
                || next.is_some_and(|start| start != ticket.start)
                || generation.is_some_and(|g| ticket.generation < g)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            next = Some(
                ticket
                    .start
                    .checked_add(u64::from(ticket.frames))
                    .ok_or(io::ErrorKind::InvalidData)?,
            );
            if generation.is_some_and(|g| g != ticket.generation) {
                // Panic replaces all voice and pedal state, including plugins
                // that ignore All Notes Off. Old audio is rejected by the host.
                synth
                    .plugin
                    .stop_processing()
                    .map_err(|e| io::Error::other(e.to_string()))?;
                synth = Instrument::load(path, id, rate, frames, &patch, state.as_deref())
                    .map_err(|e| io::Error::other(e.to_string()))?;
            }
            generation = Some(ticket.generation);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires RINDRA_TEST_SYNTH pointing to Nekobi"]
    fn non_default_preset_survives_project_state_restore() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var_os("RINDRA_TEST_SYNTH").unwrap())
            .canonicalize()?;
        let id = &crate::classes(&path)?[0].id;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Test patch.vstpreset");
        let mut original = Instrument::load(&path, id, 48000, 128, &Patch::Default, None)?;
        let param = original
            .plugin
            .get_parameters()?
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case("volume"))
            .ok_or("Expected Nekobi Volume")?;
        let target = if param.value > 0.5 { 0.25 } else { 0.75 };
        original.plugin.set_parameter(param.id, target)?;
        original.render(&[], &mut [[0.0; 2]; 128])?;
        original.plugin.save_vstpreset(&file)?;
        original.plugin.stop_processing()?;
        drop(original);
        let mut imported =
            Instrument::load(&path, id, 48000, 128, &Patch::Preset(file.clone()), None)?;
        let state = imported.plugin.save_state()?;
        imported.plugin.stop_processing()?;
        drop(imported);
        std::fs::remove_file(file)?;
        let mut restored = Instrument::load(&path, id, 48000, 128, &Patch::Restore, Some(&state))?;
        let value = restored.plugin.get_parameter(param.id)?;
        println!(
            "Volume · original {} · edited {target} · restored {value}",
            param.value
        );
        assert!((value - target).abs() < 0.001);
        restored.plugin.stop_processing()?;
        Ok(())
    }
}
