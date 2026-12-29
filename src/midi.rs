//! Device discovery and liveness belong to the control thread. Each input
//! callback owns one producer and never waits for a reader.
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort};
use rindra_core::Message;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CAPACITY: usize = 256;
pub(crate) const MAX_INPUTS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub at: Instant,
    pub channel: u8,
    pub message: Message,
}

fn decode(bytes: &[u8]) -> Option<(u8, Message)> {
    let &[status, key @ 0..=127, velocity @ 0..=127] = bytes else {
        return None;
    };
    let message = match status >> 4 {
        8 => Message::NoteOff { key, velocity },
        9 if velocity == 0 => Message::NoteOff { key, velocity },
        9 => Message::NoteOn { key, velocity },
        11 if key == 64 => Message::Sustain(velocity),
        _ => return None,
    };
    Some(((status & 15) + 1, message))
}

pub(crate) struct Writer {
    queue: Producer<Event>,
    lost: Arc<AtomicBool>,
    #[cfg(feature = "audio")]
    controls: Vec<ControlWriter>,
}

pub struct Reader {
    pub queue: Consumer<Event>,
    lost: Arc<AtomicBool>,
}

impl Reader {
    #[cfg(feature = "audio")]
    pub fn stop(&self) {
        self.lost.store(true, Ordering::Release);
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }
}

pub(crate) fn pipe() -> (Writer, Reader) {
    let (tx, rx) = RingBuffer::new(CAPACITY);
    let lost = Arc::new(AtomicBool::new(false));
    (
        Writer {
            queue: tx,
            lost: lost.clone(),
            #[cfg(feature = "audio")]
            controls: Vec::new(),
        },
        Reader { queue: rx, lost },
    )
}

impl Writer {
    // Subscribe once per physical control, before opening the MIDI port.
    #[cfg(feature = "audio")]
    pub fn watch_control(&mut self, channel: u8, cc: u8) -> ControlReader {
        let (tx, rx) = RingBuffer::new(CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        self.controls.push(ControlWriter {
            channel,
            cc,
            queue: tx,
            overflow: overflow.clone(),
        });
        ControlReader {
            queue: rx,
            overflow,
            lost: self.lost.clone(),
        }
    }

    pub(crate) fn capture(&mut self, at: Instant, bytes: &[u8]) {
        if self.lost.load(Ordering::Acquire) {
            return;
        }
        #[cfg(feature = "audio")]
        if let &[status @ 0xb0..=0xbf, cc @ 0..=119, position @ 0..=127] = bytes
            && cc != 64
        {
            for control in &mut self.controls {
                if control.channel == (status & 15) + 1 && control.cc == cc {
                    if !control.overflow.load(Ordering::Acquire)
                        && control.queue.push(position).is_err()
                    {
                        control.overflow.store(true, Ordering::Release);
                    }
                    break;
                }
            }
            return;
        }
        if let Some((channel, message)) = decode(bytes)
            && self
                .queue
                .push(Event {
                    at,
                    channel,
                    message,
                })
                .is_err()
        {
            // We can no longer pair attacks and releases. Retire this input
            // through a path that works even with a completely full queue.
            self.lost.store(true, Ordering::Release);
        }
    }
}

// A sweep must never consume the slots needed for a note or pedal release.
#[cfg(feature = "audio")]
struct ControlWriter {
    channel: u8,
    cc: u8,
    queue: Producer<u8>,
    overflow: Arc<AtomicBool>,
}

#[cfg(feature = "audio")]
pub(crate) struct ControlReader {
    queue: Consumer<u8>,
    overflow: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
}

#[cfg(feature = "audio")]
impl ControlReader {
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// A gap could conceal a marker crossing. Discard the incomplete sweep
    /// before accepting new positions and tell the caller to rearm Pickup.
    pub fn positions(&mut self) -> Option<impl Iterator<Item = u8> + '_> {
        if self.lost() {
            return None;
        }
        if self.overflow.load(Ordering::Acquire) {
            while self.queue.pop().is_ok() {}
            self.overflow.store(false, Ordering::Release);
            return None;
        }
        Some((0..self.queue.slots()).map(|_| self.queue.pop().unwrap()))
    }
}

fn client() -> Result<MidiInput, String> {
    MidiInput::new("Rindra").map_err(|e| format!("Cannot open MIDI input: {e}"))
}

pub fn list() -> Result<(), String> {
    let midi = client()?;
    let ports = midi.ports();
    if ports.is_empty() {
        println!("No MIDI inputs detected.");
    }
    for port in ports {
        if let Ok(name) = midi.port_name(&port) {
            println!("{name}\n  {}", port.id());
        }
    }
    Ok(())
}

fn select(midi: &MidiInput, id: &str) -> Option<MidiInputPort> {
    let mut matching = midi.ports().into_iter().filter(|p| p.id() == id);
    let port = matching.next()?;
    matching.next().is_none().then_some(port)
}

struct Port {
    id: String,
    name: String,
    lost: Arc<AtomicBool>,
    connection: Option<MidiInputConnection<Writer>>,
}

pub struct Inputs {
    watcher: MidiInput,
    ports: Vec<Port>,
    next_poll: Instant,
}

impl Inputs {
    pub fn open(ids: &[String]) -> Result<(Self, Vec<Reader>), String> {
        Self::open_with(ids, |_, _| {})
    }

    pub fn open_with(
        ids: &[String],
        mut setup: impl FnMut(usize, &mut Writer),
    ) -> Result<(Self, Vec<Reader>), String> {
        if !(1..=MAX_INPUTS).contains(&ids.len()) {
            return Err(format!("Choose 1 to {MAX_INPUTS} IDs from rindra inputs."));
        }
        let mut ports = Vec::new();
        let mut readers = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            if id.is_empty() || ids[..index].contains(id) {
                return Err(format!("Empty or repeated MIDI input ID '{id}'."));
            }
            let mut midi = client()?;
            midi.ignore(Ignore::All);
            let port = select(&midi, id).ok_or_else(|| {
                format!("MIDI input '{id}' missing or ambiguous. Run rindra inputs.")
            })?;
            let name = midi.port_name(&port).map_err(|e| e.to_string())?;
            let (mut writer, reader) = pipe();
            setup(index, &mut writer);
            let lost = reader.lost.clone();
            let connection = midi
                .connect(
                    &port,
                    "Rindra input",
                    // The backend's timestamp origin differs between connections.
                    // Stamp arrival on the same monotonic clock as the audio thread.
                    |_, bytes, writer| writer.capture(Instant::now(), bytes),
                    writer,
                )
                .map_err(|e| format!("Cannot open '{name}': {e}"))?;
            println!("Input {} · {name}", index + 1);
            ports.push(Port {
                id: id.clone(),
                name,
                lost,
                connection: Some(connection),
            });
            readers.push(reader);
        }
        Ok((
            Self {
                watcher: client()?,
                ports,
                next_poll: Instant::now(),
            },
            readers,
        ))
    }

    /// No automatic reassignment, including when a port number is reused.
    pub fn poll(&mut self) -> Result<(), String> {
        let now = Instant::now();
        if now < self.next_poll {
            return Ok(());
        }
        self.next_poll = now + Duration::from_millis(100);
        for port in &mut self.ports {
            if port.connection.is_none() {
                continue;
            }
            let reason = if port.lost.load(Ordering::Acquire) {
                "MIDI queue or routing capacity exceeded"
            } else if select(&self.watcher, &port.id)
                .and_then(|p| self.watcher.port_name(&p).ok())
                .as_ref()
                != Some(&port.name)
            {
                "MIDI input disconnected or changed"
            } else {
                continue;
            };
            port.lost.store(true, Ordering::Release);
            eprintln!("{reason} · {} · input stopped", port.name);
            port.connection = None;
        }
        if self.ports.iter().all(|port| port.connection.is_none()) {
            return Err("All MIDI inputs stopped. Check connections and run rindra inputs.".into());
        }
        Ok(())
    }
}

pub fn monitor(ids: &[String]) -> Result<(), String> {
    let (mut inputs, mut readers) = Inputs::open(ids)?;
    let start = Instant::now();
    println!("Listening · Ctrl+C to stop");
    loop {
        inputs.poll()?;
        for (index, reader) in readers.iter_mut().enumerate() {
            if reader.lost() {
                continue;
            }
            for _ in 0..reader.queue.slots() {
                if let Ok(event) = reader.queue.pop() {
                    println!(
                        "{:>8} ms · Input {} · Ch {} · {:?}",
                        event.at.saturating_duration_since(start).as_millis(),
                        index + 1,
                        event.channel,
                        event.message
                    );
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_preserves_channel_velocity_and_pedal_edges() {
        assert_eq!(
            decode(&[0x9f, 60, 99]),
            Some((
                16,
                Message::NoteOn {
                    key: 60,
                    velocity: 99
                }
            ))
        );
        assert_eq!(
            decode(&[0x90, 60, 0]),
            Some((
                1,
                Message::NoteOff {
                    key: 60,
                    velocity: 0
                }
            ))
        );
        assert_eq!(
            decode(&[0x81, 60, 33]),
            Some((
                2,
                Message::NoteOff {
                    key: 60,
                    velocity: 33
                }
            ))
        );
        for value in [0, 63, 64, 127] {
            assert_eq!(
                decode(&[0xb5, 64, value]),
                Some((6, Message::Sustain(value)))
            );
        }
        for bytes in [
            &[0x90, 60][..],
            &[0x90, 128, 8],
            &[0x90, 60, 255],
            &[0xb0, 7, 1],
            &[0xf8],
            &[0x90, 1, 1, 1],
        ] {
            assert!(decode(bytes).is_none());
        }
    }

    #[test]
    #[cfg(feature = "audio")]
    fn mapped_cc_traffic_has_independent_capacity_and_never_takes_a_release() {
        let (mut tx, mut rx) = pipe();
        let mut fast = tx.watch_control(16, 21);
        let mut other = tx.watch_control(1, 21);
        let now = Instant::now();
        tx.capture(now, &[0x9f, 60, 90]);
        tx.capture(now, &[0xbf, 64, 127]);
        for _ in 0..=CAPACITY {
            tx.capture(now, &[0xbf, 21, 12]);
            tx.capture(now, &[0xb0, 22, 100]);
            tx.capture(now, &[0xb0, 21, 128]);
        }
        tx.capture(now, &[0xb0, 21, 10]);
        tx.capture(now, &[0xb0, 21, 127]);
        tx.capture(now, &[0x9f, 60, 0]);
        tx.capture(now, &[0xbf, 64, 0]);
        assert!(!rx.lost());
        assert_eq!(rx.queue.slots(), 4);
        let messages = std::array::from_fn::<_, 4, _>(|_| rx.queue.pop().unwrap().message);
        assert_eq!(
            messages,
            [
                Message::NoteOn {
                    key: 60,
                    velocity: 90
                },
                Message::Sustain(127),
                Message::NoteOff {
                    key: 60,
                    velocity: 0
                },
                Message::Sustain(0),
            ]
        );
        assert!(fast.positions().is_none());
        assert!(other.positions().unwrap().eq([10, 127]));
        tx.capture(now, &[0xbf, 21, 65]);
        assert!(fast.positions().unwrap().eq([65]));
        rx.stop();
        assert!(fast.lost() && other.lost());
    }

    #[test]
    fn lost_release_stops_only_its_input_even_if_space_returns() {
        let (mut tx, mut rx) = pipe();
        let (mut other, mut healthy) = pipe();
        let now = Instant::now();
        for _ in 0..CAPACITY {
            tx.capture(now, &[0x90, 60, 100]);
        }
        assert!(!rx.lost());
        tx.capture(now, &[0x80, 60, 0]);
        assert!(rx.lost());
        rx.queue.pop().unwrap();
        tx.capture(now, &[0x90, 61, 100]);
        assert_eq!(rx.queue.slots(), CAPACITY - 1);
        other.capture(now, &[0x90, 61, 100]);
        assert_eq!(healthy.queue.pop().unwrap().at, now);
        assert!(!healthy.lost());
    }
}

#[cfg(all(test, target_os = "linux"))]
pub mod virtual_ports {
    use super::*;
    use midir::os::unix::VirtualOutput;
    use midir::{MidiOutput, MidiOutputConnection};

    pub fn keyboard(label: &str) -> (String, MidiOutputConnection) {
        let name = format!("Rindra-test-{}-{label}", std::process::id());
        let tx = MidiOutput::new(&name)
            .unwrap()
            .create_virtual("Keys")
            .unwrap();
        let midi = client().unwrap();
        let id = midi
            .ports()
            .into_iter()
            .find(|p| {
                midi.port_name(p)
                    .is_ok_and(|n| n.starts_with(&format!("{name}:Keys ")))
            })
            .unwrap()
            .id();
        (id, tx)
    }

    fn wait(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !ready() {
            assert!(Instant::now() < deadline, "Timed out waiting for ALSA");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    #[ignore = "requires the Linux ALSA sequencer"]
    fn two_virtual_keyboards_survive_one_unplug() {
        let (a, mut first) = keyboard("A");
        let (b, mut second) = keyboard("B");
        let (mut inputs, mut rx) = Inputs::open(&[a, b]).unwrap();
        first.send(&[0x90, 60, 98]).unwrap();
        first.send(&[0xb0, 64, 127]).unwrap();
        first.send(&[0x90, 60, 0]).unwrap();
        second.send(&[0x9f, 60, 65]).unwrap();
        wait(|| rx[0].queue.slots() == 3 && rx[1].queue.slots() == 1);
        assert_eq!(
            rx[0].queue.pop().unwrap().message,
            Message::NoteOn {
                key: 60,
                velocity: 98
            }
        );
        assert_eq!(rx[0].queue.pop().unwrap().message, Message::Sustain(127));
        assert_eq!(
            rx[0].queue.pop().unwrap().message,
            Message::NoteOff {
                key: 60,
                velocity: 0
            }
        );
        assert_eq!(rx[1].queue.pop().unwrap().channel, 16);
        inputs.poll().unwrap();
        drop(first);
        wait(|| {
            inputs.poll().unwrap();
            rx[0].lost()
        });
        assert!(!rx[1].lost());
        second.send(&[0x8f, 60, 3]).unwrap();
        wait(|| !rx[1].queue.is_empty());
        assert_eq!(
            rx[1].queue.pop().unwrap().message,
            Message::NoteOff {
                key: 60,
                velocity: 3
            }
        );
        drop(second);
        wait(|| inputs.poll().is_err());
    }
}
