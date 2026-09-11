//! Process supervision stays on the control thread. Only the ring endpoint
//! and two atomic counters cross into the device callback.
use super::{bundle, choose, inspect, text, worker};
use rindra_core::{Output, Ticket};
use rindra_protocol::{self as wire, Reply, Request};
use rindra_transport::{Fault, Host};
use std::io;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU64, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

const ACTIVE: u8 = 0;
const DISCONNECTED: u8 = 1;
const BACKLOG: u8 = 2;
const INVALID: u8 = 3;
const NONFINITE: u8 = 4;
const EXITED: u8 = 5;

#[derive(Default)]
struct Health {
    state: AtomicU8,
    misses: AtomicU64,
}

pub struct Remote {
    host: Host,
    health: Arc<Health>,
}

impl Remote {
    pub fn stop(&self) {
        let _ = self.health.state.compare_exchange(
            ACTIVE,
            DISCONNECTED,
            Ordering::Release,
            Ordering::Relaxed,
        );
    }

    pub fn render(&mut self, ticket: Ticket, events: &[Output], samples: &mut [[f32; 2]]) -> bool {
        if self.health.state.load(Ordering::Acquire) == ACTIVE {
            match self.host.cycle(ticket, events, samples) {
                Ok(missed) => {
                    if missed {
                        self.health.misses.fetch_add(1, Ordering::Relaxed);
                    }
                    return true;
                }
                Err(fault) => {
                    let state = match fault {
                        Fault::Full => BACKLOG,
                        Fault::Invalid => INVALID,
                        Fault::NonFinite => NONFINITE,
                    };
                    self.health.state.store(state, Ordering::Release);
                }
            }
        }
        samples.fill([0.0; 2]);
        false
    }
}

pub struct Process {
    child: Child,
    health: Arc<Health>,
    name: String,
    retired: bool,
}

impl Process {
    pub fn load(
        path: &Path,
        class: Option<&str>,
        instrument: usize,
        rate: u32,
        frames: u32,
    ) -> Result<(Self, Remote), String> {
        if !bundle(path) {
            return Err("Select a native .vst3 bundle.".into());
        }
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let classes = inspect(&path).map_err(|e| text(&e))?;
        let selected = choose(&classes, class)?;
        let (host, address) = Host::create(frames).map_err(|e| e.to_string())?;
        let health = Arc::new(Health::default());
        let mut child = worker::command(&path)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut stdout = child.stdout.take().unwrap();
        let mut process = Self {
            child,
            health: health.clone(),
            name: format!("Instrument {} · {}", instrument + 1, text(&selected.name)),
            retired: false,
        };
        let request = Request::Live {
            id: selected.id.clone(),
            rate,
            frames,
            address,
            instrument: instrument as u32,
        };
        wire::send(process.child.stdin.as_mut().unwrap(), &request).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("Rindra startup".into())
            .spawn(move || {
                let reply = wire::receive::<Reply>(&mut stdout);
                let _ = tx.send(reply);
                // Some plugins log to stdout after startup. Keep the pipe drained.
                let _ = io::copy(&mut stdout, &mut io::sink());
            })
            .map_err(|e| e.to_string())?;
        let response = rx
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "Worker startup timed out.")?
            .map_err(|e| format!("Missing or invalid worker reply: {e}"))?;
        match response {
            Reply::Ready {
                id,
                channels,
                latency_samples,
                pedal,
            } if id == selected.id && channels > 0 => {
                println!(
                    "{} · worker {} · {} channels · reported latency {} samples · Ch 1 pedal mapping {}",
                    process.name,
                    process.child.id(),
                    channels,
                    latency_samples,
                    if pedal { "yes" } else { "no" }
                );
                Ok((process, Remote { host, health }))
            }
            Reply::Failed(reason) => Err(text(&reason)),
            _ => Err("Unexpected instrument identity or worker response.".into()),
        }
    }

    pub fn active(&mut self) -> bool {
        if self.retired {
            let _ = self.child.try_wait();
            return false;
        }
        let reason = match self.child.try_wait() {
            Ok(Some(status)) => format!("worker exited ({status})"),
            Err(e) => e.to_string(),
            Ok(None) => {
                let message = match self.health.state.load(Ordering::Acquire) {
                    ACTIVE => return true,
                    DISCONNECTED => "input disconnected or routing stopped",
                    BACKLOG => "worker fell behind and filled its queue",
                    NONFINITE => "non-finite audio",
                    _ => "invalid worker reply",
                };
                let _ = self.child.kill();
                message.to_owned()
            }
        };
        self.health.state.store(EXITED, Ordering::Release);
        self.retired = true;
        eprintln!("{} muted · {reason}", self.name);
        false
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // EOF ends the worker loop even if the host exits unexpectedly.
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_millis(350);
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        println!(
            "{} · {} late worker callbacks",
            self.name,
            self.health.misses.load(Ordering::Relaxed)
        );
    }
}

#[cfg(test)]
pub(crate) fn simulated(delay: u32) -> (Remote, rindra_transport::Worker) {
    let (host, address) = Host::create(delay).unwrap();
    (
        Remote {
            host,
            health: Arc::default(),
        },
        rindra_transport::Worker::open(&address).unwrap(),
    )
}
