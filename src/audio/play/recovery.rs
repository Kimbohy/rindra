//! One manual replacement at a time. Both directions are bounded. The audio
//! thread only swaps prepared handles and returns the old mapping for cleanup.
use super::{Player, Sound, options::Options};
use crate::plugins::live::{Catalog, Plugin, Process, Remote};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;

struct Swap {
    index: usize,
    endpoint: Option<Box<Remote>>,
    accepted: bool,
}

pub(super) struct Port {
    requests: Consumer<Swap>,
    replies: Producer<Swap>,
}

impl Player {
    pub(super) fn apply_replacement(&mut self) {
        let Some(port) = &mut self.recovery else {
            return;
        };
        if port.replies.slots() == 0 {
            return;
        }
        let Ok(mut request) = port.requests.pop() else {
            return;
        };
        let index = request.index;
        let layer = &mut self.instruments[index];
        if let Sound::Plugin(remote) = &mut layer.sound
            && self
                .engine
                .is_connected(self.keyboards[layer.input].connection)
            && remote.as_ref().is_none_or(|r| !r.active())
        {
            // All queued MIDI for this block was routed to the previous
            // generation. Subsequent releases cannot target the new voices.
            self.engine.stop(index);
            let generation = self.engine.generation(index).unwrap();
            if self.engine.enable(index, generation) {
                std::mem::swap(remote, &mut request.endpoint);
                request.accepted = true;
            }
        }
        // This is the sole producer and we reserved room above.
        port.replies.push(request).unwrap();
    }
}

struct Prepared {
    plugin: Plugin,
    process: Process,
    endpoint: Box<Remote>,
}

type Job = JoinHandle<Result<Prepared, String>>;

pub(super) struct Recovery {
    requests: Producer<Swap>,
    replies: Consumer<Swap>,
    loading: Option<(usize, Job)>,
    closing: Arc<AtomicBool>,
    waiting: Option<(Plugin, Process)>,
}

impl Recovery {
    pub fn attach(player: &mut Player) -> Self {
        let (requests, rx) = RingBuffer::new(1);
        let (tx, replies) = RingBuffer::new(1);
        player.recovery = Some(Port {
            requests: rx,
            replies: tx,
        });
        Self {
            requests,
            replies,
            loading: None,
            closing: Default::default(),
            waiting: None,
        }
    }

    pub fn retry(
        &mut self,
        number: usize,
        options: &Options<'_>,
        processes: &[Option<Process>],
        rate: u32,
    ) -> Result<(), String> {
        if number == 0 || number > processes.len() {
            return Err("Choose an instrument number from the startup list.".into());
        }
        let index = number - 1;
        if processes[index].is_some() {
            return Err(format!("Instrument {number} is already running."));
        }
        if self.loading.is_some() || self.waiting.is_some() {
            return Err("Another instrument is still loading. Retry after it finishes.".into());
        }
        let mut plugin = options.layers[index].plugin.clone();
        let roots = options.roots.clone();
        let delay = options.frames.unwrap();
        let closing = self.closing.clone();
        let job = std::thread::Builder::new()
            .name("Rindra retry".into())
            .spawn(move || {
                if !plugin.path.exists()
                    && let Some(saved) = &plugin.snapshot
                {
                    plugin.path = Catalog::scan_until(&roots, || closing.load(Ordering::Acquire))
                        .resolve(&saved.class)?;
                }
                if closing.load(Ordering::Acquire) {
                    return Err("Playback stopped.".into());
                }
                let (process, remote) = Process::load(&mut plugin, index, rate, delay)?;
                Ok(Prepared {
                    plugin,
                    process,
                    endpoint: Box::new(remote),
                })
            })
            .map_err(|e| e.to_string())?;
        self.loading = Some((index, job));
        Ok(())
    }

    pub fn poll(&mut self, options: &mut Options<'_>, processes: &mut [Option<Process>]) {
        for slot in processes.iter_mut() {
            if slot.as_mut().is_some_and(|p| !p.active()) {
                *slot = None;
            }
        }
        if let Ok(reply) = self.replies.pop() {
            let (plugin, process) = self.waiting.take().unwrap();
            if reply.accepted {
                options.layers[reply.index].plugin = plugin;
                processes[reply.index] = Some(process);
                println!("Instrument {} rejoined · play fresh notes", reply.index + 1);
            } else {
                eprintln!(
                    "Instrument {} could not rejoin. Check its keyboard.",
                    reply.index + 1
                );
            }
        }
        if self
            .loading
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished())
        {
            let (index, job) = self.loading.take().unwrap();
            match job.join().unwrap_or_else(|_| Err("Loader stopped.".into())) {
                Ok(mut ready) => {
                    if !ready.process.active() {
                        return;
                    }
                    self.waiting = Some((ready.plugin, ready.process));
                    self.requests
                        .push(Swap {
                            index,
                            endpoint: Some(ready.endpoint),
                            accepted: false,
                        })
                        .unwrap();
                }
                Err(e) => eprintln!("Instrument {} remains offline · {e}", index + 1),
            }
        }
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        // The audio stream is down. Let the current bounded worker startup
        // finish or time out so a hung native child is still killed and reaped.
        self.closing.store(true, Ordering::Release);
        if let Some((_, job)) = self.loading.take() {
            let _ = job.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::play::{Instrument, mix::Controller, tests::worker_block},
        midi,
        plugins::live::simulated,
    };
    use rindra_core::Message;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn rejoin_skips_held_and_queued_attacks_and_keeps_the_other_timeline() {
        let (mut input, reader) = midi::pipe();
        let (live, mut first) = simulated(8);
        let (failed, mut stalled) = simulated(8);
        let args: Vec<_> = "kb --vst3 piano.vst3 --gain 0 \
            --vst3 pad.vst3 --keys 60 60 --layer-transpose +12 \
            --velocity 80 127 --velocity-ramp 110 \
            --bus group keys --send 2 main off --send 2 keys -40 --send keys main 0"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        let layers = options
            .layers
            .iter()
            .zip([live, failed])
            .map(|(spec, remote)| Instrument::plugin(spec, Some(Box::new(remote))))
            .collect();
        let mut player = Player::prepare(
            48000,
            vec![reader],
            Arc::default(),
            layers,
            8,
            options.routing.bind(2).unwrap(),
        )
        .unwrap();
        let mut mixer = Controller::attach(&mut player);
        let mut recovery = Recovery::attach(&mut player);
        let (new, mut replacement) = simulated(8);
        let mut endpoint = Some(Box::new(new));
        let now = Instant::now();
        let on = |key, velocity| Message::NoteOn { key, velocity };
        let off = |key| Message::NoteOff { key, velocity: 0 };
        let down = Message::Sustain(127);
        let up = Message::Sustain(0);
        for i in 0..17 {
            // Sustain both layers, then stall the second worker. A held
            // pedal may reach the replacement, but no old notes may follow.
            if i == 0 {
                input.capture(now, &[0x90, 60, 90]);
                input.capture(now, &[0xb0, 64, 127]);
                input.capture(now, &[0x80, 60, 0]);
            }
            if i == 16 {
                input.capture(now, &[0xb0, 64, 0]);
            }
            if matches!(i, 1 | 11 | 14) {
                input.capture(now, &[0x90, 60, 90]);
            }
            if matches!(i, 12 | 13 | 15) {
                input.capture(now, &[0x80, 60, 0]);
            }
            // The replacement must still ignore notes outside its single key.
            if i == 12 {
                input.capture(now, &[0x90, 61, 110]);
            }
            if i == 13 {
                input.capture(now, &[0x80, 61, 0]);
            }
            if i == 11 {
                assert!(player.engine.skipped_layers().count() > 0);
                mixer.command(&mut options, "send 2 keys -20").unwrap();
                recovery
                    .requests
                    .push(Swap {
                        index: 1,
                        endpoint: endpoint.take(),
                        accepted: false,
                    })
                    .unwrap();
            }
            player.block(now, 8).unwrap();
            if i == 11 {
                let reply = recovery.replies.pop().unwrap();
                assert!(reply.accepted);
                assert!(!reply.endpoint.unwrap().active());
            }
            let (ticket, events) = worker_block(&mut first, 1, 0.1);
            assert_eq!(ticket.generation, 0);
            assert_eq!(ticket.start, i * 8);
            let expected: &[Message] = match i {
                0 => &[on(60, 90), down, off(60)],
                1 | 11 | 14 => &[on(60, 90)],
                12 => &[off(60), on(61, 110)],
                13 => &[off(60), off(61)],
                15 => &[off(60)],
                16 => &[up],
                _ => &[],
            };
            assert_eq!(events, expected, "piano block {i}");
            if i == 0 {
                let (_, events) = worker_block(&mut stalled, 1, 0.0);
                assert_eq!(events, [on(72, 37), down, off(72)]);
            }
            if i >= 12 {
                let level = if i == 14 { 0.5 } else { 0.0 };
                let (ticket, events) = worker_block(&mut replacement, 1, level);
                assert!(ticket.generation > 0);
                assert_eq!(ticket.start, i * 8);
                let expected: &[Message] = match i {
                    12 => &[down],
                    14 => &[on(72, 37)],
                    15 => &[off(72)],
                    16 => &[up],
                    _ => &[],
                };
                assert_eq!(events, expected, "replacement block {i}");
            }
            if i > 0 {
                // A fresh attack at 14 returns one block later through the
                // send edited while the old generation was offline.
                let expected = if i == 15 { 0.15 } else { 0.1 };
                assert!(
                    player.feeds[0].samples[..8]
                        .iter()
                        .flatten()
                        .all(|s| (s - expected).abs() < 1e-6)
                );
            }
        }
    }
}
