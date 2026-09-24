use crate::mixer::Mixer;
use crate::worker::Worker;
use crate::{Command, Connection, Message, Pedal, Scene, Source, Ticket, Timed, Transpose};

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Includes presses that matched no playable layer.
    pub presses: usize,
    pub events_per_worker: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            presses: 512,
            events_per_worker: 1024,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub struct Statistics {
    pub late: u64,
    pub invalid: u64,
    pub stale_inputs: u64,
    pub unmatched_releases: u64,
    pub press_overflows: u64,
    pub queue_overflows: u64,
    pub rejected_scenes: u64,
}

#[derive(Default)]
struct Input {
    generation: u64,
    connected: bool,
    pedal: [u8; 16],
}

struct Press {
    id: u64,
    source: Source,
    key: u8,
}

struct Voice {
    press: u64,
    input: usize,
    instrument: usize,
    generation: u64,
    channel: u8,
    key: u8,
}

/// A single-owner router. All variable storage is reserved during preparation.
/// Each connection has its own identity, independent of its MIDI channel.
pub struct Engine {
    inputs: Vec<Input>,
    pub(crate) workers: Vec<Worker>,
    pub(crate) mixer: Mixer,
    scenes: Vec<Scene>,
    scene: Option<usize>,
    next_scene: Option<usize>,
    transpose: i8,
    next_transpose: Option<i8>,
    presses: Vec<Press>,
    voices: Vec<Voice>,
    next_press: u64,
    clock: u64,
    stats: Statistics,
}

impl Engine {
    /// Each scene index represents one position in a prepared setlist.
    /// Instruments start ready. Stop unavailable ones before the first block.
    pub fn new(
        inputs: usize,
        instruments: usize,
        scenes: Vec<Scene>,
        limits: Limits,
    ) -> Result<Self, &'static str> {
        if scenes.is_empty() || limits.presses == 0 || limits.events_per_worker == 0 {
            return Err("a scene and nonzero pool sizes are required");
        }
        let valid = |s: Source| s.input < inputs && (1..=16).contains(&s.channel);
        let mut max_layers = 0;
        for scene in &scenes {
            max_layers = max_layers.max(scene.layers.len());
            for (i, layer) in scene.layers.iter().enumerate() {
                if !valid(layer.source)
                    || !(1..=16).contains(&layer.output_channel)
                    || layer.instrument >= instruments
                    || layer.keys.is_empty()
                    || *layer.keys.end() > 127
                {
                    return Err("invalid layer endpoint or key range");
                }
                if let Pedal::Immediate(s) | Pedal::NextPress(s) = layer.pedal
                    && !valid(s)
                {
                    return Err("invalid sustain source");
                }
                if scene.layers[..i].iter().any(|other| {
                    other.instrument == layer.instrument
                        && other.output_channel == layer.output_channel
                        && other.pedal != layer.pedal
                }) {
                    return Err("one instrument channel cannot have conflicting pedal rules");
                }
            }
        }
        let voices = limits
            .presses
            .checked_mul(max_layers)
            .ok_or("voice capacity overflow")?;
        Ok(Self {
            inputs: (0..inputs).map(|_| Input::default()).collect(),
            workers: (0..instruments)
                .map(|_| Worker::new(limits.events_per_worker))
                .collect(),
            mixer: Mixer::new(instruments),
            scenes,
            scene: None,
            next_scene: Some(0),
            transpose: 0,
            next_transpose: None,
            presses: Vec::with_capacity(limits.presses),
            voices: Vec::with_capacity(voices),
            next_press: 0,
            clock: 0,
            stats: Statistics::default(),
        })
    }

    pub fn connect(&mut self, input: usize) -> Option<Connection> {
        let state = self.inputs.get_mut(input)?;
        if state.connected {
            return None;
        }
        state.generation += 1;
        state.connected = true;
        Some(Connection {
            input,
            generation: state.generation,
        })
    }

    /// False after removal, press exhaustion or replacement by a newer input.
    pub fn is_connected(&self, port: Connection) -> bool {
        self.inputs
            .get(port.input)
            .is_some_and(|s| s.connected && s.generation == port.generation)
    }

    pub fn sample(&self) -> u64 {
        self.clock
    }
    pub fn scene(&self) -> Option<usize> {
        self.scene
    }
    pub fn transpose(&self) -> i8 {
        self.transpose
    }
    pub fn held_presses(&self) -> usize {
        self.presses.len()
    }
    pub fn statistics(&self) -> Statistics {
        self.stats
    }

    /// The prepared routes are never deleted, even when their sound is offline.
    pub fn skipped_layers(&self) -> impl Iterator<Item = usize> + '_ {
        self.scene
            .into_iter()
            .flat_map(|id| self.scenes[id].layers.iter().enumerate())
            .filter(|(_, layer)| !self.workers[layer.instrument].enabled)
            .map(|(index, _)| index)
    }

    /// Clear the current and retiring notes and invalidate buffered results.
    /// The caller must also discard queued input from before the panic.
    pub fn panic(&mut self) {
        self.presses.clear();
        self.voices.clear();
        for input in &mut self.inputs {
            input.pedal.fill(0);
        }
        for worker in &mut self.workers {
            worker.invalidate();
        }
    }

    /// Consume the sorted prefix in [sample, sample + frames). Return its length
    /// so the caller can keep future events. Changes inside a block are deferred
    /// to the next boundary. For equal timestamps the caller supplies tie order.
    pub fn process(&mut self, frames: u32, stream: &[Timed]) -> Result<usize, &'static str> {
        if frames == 0 {
            return Err("empty sample interval");
        }
        if frames as usize > self.mixer.max_frames {
            return Err("sample interval exceeds prepared mixer size");
        }
        let end = self
            .clock
            .checked_add(u64::from(frames))
            .ok_or("sample clock overflow")?;
        let count = stream.iter().take_while(|e| e.sample < end).count();
        let events = &stream[..count];
        if events
            .windows(2)
            .any(|pair| pair[0].sample > pair[1].sample)
        {
            return Err("events must be sorted by sample");
        }
        for w in &mut self.workers {
            w.events.clear();
        }
        // Publish one plan for the entire block, before any attacks at offset 0.
        let start = self.clock;
        for event in events.iter().take_while(|e| e.sample <= start) {
            self.schedule(event.command);
        }
        if let Some(shift) = self.next_transpose.take() {
            self.transpose = shift;
        }
        if let Some(index) = self.next_scene.take() {
            let layers = &self.scenes[index].layers;
            if layers.is_empty() || layers.iter().any(|l| self.workers[l.instrument].enabled) {
                self.scene = Some(index);
            } else {
                self.stats.rejected_scenes += 1;
            }
        }
        self.sync_pedals();
        for event in events {
            if event.sample < self.clock {
                self.stats.late += 1;
            }
            let offset = event.sample.saturating_sub(self.clock) as u32;
            match event.command {
                Command::Scene(_) | Command::Transpose(_) => {
                    if offset > 0 {
                        self.schedule(event.command);
                    }
                }
                Command::Panic => self.panic(),
                Command::Disconnect(port) => {
                    if self.current(port) {
                        self.disconnect(port.input, offset);
                    }
                }
                Command::Midi {
                    connection,
                    channel,
                    message,
                } => {
                    if self.current(connection) {
                        self.midi(
                            Source {
                                input: connection.input,
                                channel,
                            },
                            message,
                            offset,
                        );
                    }
                }
            }
        }
        for (instrument, w) in self.workers.iter_mut().enumerate() {
            w.ticket = w.enabled.then_some(Ticket {
                instrument,
                generation: w.generation,
                start: self.clock,
                frames,
            });
        }
        self.mixer.interval = Some((start, frames as usize));
        self.clock = end;
        Ok(count)
    }

    fn schedule(&mut self, command: Command) {
        match command {
            Command::Scene(i) if i < self.scenes.len() => self.next_scene = Some(i),
            Command::Scene(_) => self.stats.invalid += 1,
            Command::Transpose(shift) => self.next_transpose = Some(shift),
            _ => (),
        }
    }

    fn current(&mut self, port: Connection) -> bool {
        let valid = self.is_connected(port);
        if !valid {
            self.stats.stale_inputs += 1;
        }
        valid
    }

    fn midi(&mut self, source: Source, message: Message, offset: u32) {
        if !(1..=16).contains(&source.channel) {
            self.stats.invalid += 1;
            return;
        }
        match message {
            Message::NoteOn { key, velocity } if key <= 127 && (1..=127).contains(&velocity) => {
                self.attack(source, key, velocity, offset)
            }
            Message::NoteOff { key, velocity }
            | Message::NoteOn {
                key,
                velocity: velocity @ 0,
            } if key <= 127 && velocity <= 127 => self.release(source, key, velocity, offset),
            Message::Sustain(value) if value <= 127 => self.pedal(source, value, offset),
            _ => self.stats.invalid += 1,
        }
    }

    fn attack(&mut self, source: Source, key: u8, velocity: u8, offset: u32) {
        if self.presses.len() == self.presses.capacity() {
            // Without a pairing record the next release could steal a new press.
            self.stats.press_overflows += 1;
            self.disconnect(source.input, offset);
            return;
        }
        let id = self.next_press;
        self.next_press += 1;
        self.presses.push(Press { id, source, key });
        let Some(index) = self.scene else { return };
        for layer in &self.scenes[index].layers {
            if layer.source != source || !layer.keys.contains(&key) {
                continue;
            }
            let Some(velocity) = layer.velocity.map(velocity) else {
                continue;
            };
            let shift = match layer.transpose {
                Transpose::Global => self.transpose,
                Transpose::Off => 0,
                Transpose::Custom(semitones) => semitones,
            };
            let Some(pitch) = key.checked_add_signed(shift).filter(|p| *p <= 127) else {
                continue;
            };
            let worker = &mut self.workers[layer.instrument];
            worker.send(
                offset,
                layer.output_channel,
                Message::NoteOn {
                    key: pitch,
                    velocity,
                },
                &mut self.stats.queue_overflows,
            );
            if worker.enabled {
                self.voices.push(Voice {
                    press: id,
                    input: source.input,
                    instrument: layer.instrument,
                    generation: worker.generation,
                    channel: layer.output_channel,
                    key: pitch,
                });
            }
        }
    }

    fn release(&mut self, source: Source, key: u8, velocity: u8, offset: u32) {
        let Some(index) = self
            .presses
            .iter()
            .position(|p| p.source == source && p.key == key)
        else {
            self.stats.unmatched_releases += 1;
            return;
        };
        // Preserve order for repeated MIDI 1.0 attacks on the same physical key.
        let id = self.presses.remove(index).id;
        self.release_voices(|v| v.press == id, velocity, offset);
    }

    fn release_voices(&mut self, matches: impl Fn(&Voice) -> bool, velocity: u8, offset: u32) {
        self.voices.retain(|voice| {
            if !matches(voice) {
                return true;
            }
            let worker = &mut self.workers[voice.instrument];
            if worker.generation == voice.generation {
                worker.send(
                    offset,
                    voice.channel,
                    Message::NoteOff {
                        key: voice.key,
                        velocity,
                    },
                    &mut self.stats.queue_overflows,
                );
            }
            false
        });
    }

    fn disconnect(&mut self, input: usize, offset: u32) {
        self.inputs[input].connected = false;
        self.presses.retain(|press| press.source.input != input);
        self.release_voices(|v| v.input == input, 0, offset);
        for channel in 1..=16 {
            if self.inputs[input].pedal[channel - 1] >= 64 {
                self.pedal(
                    Source {
                        input,
                        channel: channel as u8,
                    },
                    0,
                    offset,
                );
            }
        }
    }

    fn pedal(&mut self, source: Source, value: u8, offset: u32) {
        let state = &mut self.inputs[source.input].pedal[usize::from(source.channel - 1)];
        let was_down = *state >= 64;
        *state = value;
        if was_down == (value >= 64) {
            return;
        }
        if was_down {
            // Include sounds that are no longer in the scene.
            for w in &mut self.workers {
                for channel in 0..16 {
                    if w.pedals[channel] == Some(source) {
                        w.pedals[channel] = None;
                        w.send(
                            offset,
                            channel as u8 + 1,
                            Message::Sustain(value),
                            &mut self.stats.queue_overflows,
                        );
                    }
                }
            }
        } else {
            self.pedal_down(Some(source), offset);
        }
    }

    fn sync_pedals(&mut self) {
        self.pedal_down(None, 0);
    }

    /// None reconciles scene entry and worker recovery. Only an actual edge
    /// can engage a NextPress layer.
    fn pedal_down(&mut self, edge: Option<Source>, offset: u32) {
        let Some(index) = self.scene else { return };
        for layer in &self.scenes[index].layers {
            let source = match layer.pedal {
                Pedal::Ignore => continue,
                Pedal::NextPress(_) if edge.is_none() => continue,
                Pedal::Immediate(s) | Pedal::NextPress(s) => s,
            };
            if edge.is_some_and(|s| s != source) {
                continue;
            }
            let value = self.inputs[source.input].pedal[usize::from(source.channel - 1)];
            let worker = &mut self.workers[layer.instrument];
            let channel = usize::from(layer.output_channel - 1);
            if value >= 64 && worker.enabled && worker.pedals[channel].is_none() {
                worker.pedals[channel] = Some(source);
                worker.send(
                    offset,
                    layer.output_channel,
                    Message::Sustain(value),
                    &mut self.stats.queue_overflows,
                );
            }
        }
    }
}
