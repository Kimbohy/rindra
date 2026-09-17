//! Process supervision stays on the control thread. Only the ring endpoint
//! and two atomic counters cross into the device callback.
use super::{bundle, choose, inspect, text, worker};
use rindra_core::{Output, Ticket};
use rindra_protocol::{self as wire, Capture, Class, Patch, Reply, Request};
use rindra_transport::{Fault, Host};
use std::io;
use std::path::PathBuf;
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
    pub fn active(&self) -> bool {
        self.health.state.load(Ordering::Acquire) == ACTIVE
    }

    pub fn stop(&self) {
        let _ = self.health.state.compare_exchange(
            ACTIVE,
            DISCONNECTED,
            Ordering::Release,
            Ordering::Relaxed,
        );
    }

    pub fn render(&mut self, ticket: Ticket, events: &[Output], samples: &mut [[f32; 2]]) -> bool {
        if self.active() {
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

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub class: Class,
    pub bytes: Arc<[u8]>,
    pub captured_at: u64,
}

#[derive(Clone, Default)]
pub struct Plugin {
    pub path: PathBuf,
    pub class: Option<String>,
    pub preset: Option<PathBuf>,
    pub snapshot: Option<Snapshot>,
}

pub struct Process {
    child: Child,
    health: Arc<Health>,
    name: String,
    retired: bool,
}

impl Process {
    pub fn load(
        plugin: &mut Plugin,
        instrument: usize,
        rate: u32,
        frames: u32,
    ) -> Result<(Self, Remote), String> {
        let path = &plugin.path;
        if !bundle(path) {
            return Err("Select a native .vst3 bundle.".into());
        }
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let classes = inspect(&path).map_err(|e| text(&e))?;
        let saved = plugin.snapshot.clone();
        let id = saved
            .as_ref()
            .map(|s| s.class.id.as_str())
            .or(plugin.class.as_deref());
        let selected = choose(&classes, id)?;
        let patch = if let Some(state) = &saved {
            if selected.vendor != state.class.vendor || selected.version != state.class.version {
                return Err("Plugin vendor or version differs from the captured patch.".into());
            }
            Patch::Restore
        } else if let Some(file) = &plugin.preset {
            Patch::Preset(file.canonicalize().map_err(|e| e.to_string())?)
        } else {
            Patch::Default
        };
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
            patch,
        };
        // A hung worker might never consume a large state frame. Include
        // both directions in the startup deadline and retain stdin for EOF.
        let mut stdin = process.child.stdin.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("Rindra startup".into())
            .spawn(move || {
                let exchange = || -> io::Result<_> {
                    wire::send(&mut stdin, &request)?;
                    if let Some(state) = saved {
                        wire::send_state(&mut stdin, &state.bytes)?;
                    }
                    let reply = wire::receive::<Reply>(&mut stdout)?;
                    let bytes = if matches!(
                        reply,
                        Reply::Ready {
                            capture: Capture::Saved,
                            ..
                        }
                    ) {
                        Some(wire::receive_state(&mut stdout)?)
                    } else {
                        None
                    };
                    Ok((reply, bytes, stdin))
                };
                let _ = tx.send(exchange());
                // Some plugins log to stdout after startup. Keep the pipe drained.
                let _ = io::copy(&mut stdout, &mut io::sink());
            })
            .map_err(|e| e.to_string())?;
        let (response, bytes, stdin) = rx
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "Worker startup timed out.")?
            .map_err(|e| format!("Missing or invalid worker reply: {e}"))?;
        process.child.stdin = Some(stdin);
        match response {
            Reply::Ready {
                id,
                channels,
                latency_samples,
                pedal,
                capture,
            } if id == selected.id && channels > 0 => {
                match (capture, bytes, &plugin.snapshot) {
                    (Capture::Saved, Some(bytes), None) => {
                        plugin.snapshot = Some(Snapshot {
                            class: selected.clone(),
                            bytes: bytes.into(),
                            captured_at: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs(),
                        });
                    }
                    (Capture::Restored, None, Some(_)) => {}
                    (Capture::Unavailable(reason), None, None) => {
                        eprintln!(
                            "{} · patch capture unavailable · {}",
                            process.name,
                            text(&reason)
                        );
                    }
                    _ => return Err("Unexpected patch response.".into()),
                }
                plugin.class = Some(id);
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

/// Resolve only against local search roots, never paths inside a rack.
pub struct Catalog(Vec<(Class, PathBuf)>);

impl Catalog {
    pub fn scan_until(roots: &[PathBuf], cancelled: impl Fn() -> bool) -> Self {
        let roots = if roots.is_empty() {
            super::defaults()
                .into_iter()
                .filter(|p| p.exists())
                .collect()
        } else {
            roots.to_vec()
        };
        let mut entries = vec![];
        let found = super::discover(roots);
        for error in found.errors {
            eprintln!("Plugin search · {}", text(&error));
        }
        for path in found.paths {
            if cancelled() {
                break;
            }
            match inspect(&path) {
                Ok(classes) => entries.extend(classes.into_iter().map(|c| (c, path.clone()))),
                Err(e) => eprintln!("Skipped {} · {}", path.display(), text(&e)),
            }
        }
        Self(entries)
    }

    pub fn resolve(&self, class: &Class) -> Result<PathBuf, String> {
        let mut found = self.0.iter().filter(|(c, _)| {
            c.id.eq_ignore_ascii_case(&class.id)
                && c.vendor == class.vendor
                && c.version == class.version
        });
        let Some((_, path)) = found.next() else {
            return Err(format!(
                "Missing {} {} · check --plugins and the installed version",
                text(&class.name),
                text(&class.version)
            ));
        };
        if found.next().is_some() {
            return Err(format!(
                "Multiple matches for {} · narrow --plugins",
                text(&class.name)
            ));
        }
        Ok(path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_requires_one_match_with_the_right_vendor_and_version() {
        let class = Class {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "Piano".into(),
            vendor: "One".into(),
            version: "1".into(),
            categories: vec![],
        };
        let mut catalog = Catalog(vec![(class.clone(), "A.vst3".into())]);
        assert!(
            catalog
                .resolve(&Class {
                    vendor: "Two".into(),
                    ..class.clone()
                })
                .is_err()
        );
        assert!(
            catalog
                .resolve(&Class {
                    version: "2".into(),
                    ..class.clone()
                })
                .is_err()
        );
        assert_eq!(catalog.resolve(&class).unwrap(), PathBuf::from("A.vst3"));
        catalog.0.push((class.clone(), "B.vst3".into()));
        assert!(catalog.resolve(&class).is_err());
    }
}
