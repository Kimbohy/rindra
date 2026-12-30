//! One-way inspection on the control thread. The player never reads a byte
//! from clients and never hands out a console or command sender.
use rindra_control::{MAX_REPLY_BYTES, Status};
use std::io::{self, Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};
use tempfile::TempDir;

pub(super) struct Inspection {
    directory: TempDir,
    listener: UnixListener,
    buffer: Vec<u8>,
    next: Instant,
}

impl Inspection {
    pub fn start(enabled: bool) -> Option<Self> {
        if !enabled {
            return None;
        }
        match Self::open() {
            Ok(server) => {
                println!(
                    "Read-only inspection · rindra-mcp {}",
                    server.directory.path().join("status.sock").display()
                );
                println!(
                    "Sharing MIDI activity, layers, mixer and meters with local readers. Type inspect off to stop."
                );
                Some(server)
            }
            Err(error) => {
                eprintln!("Inspection off · {error}");
                None
            }
        }
    }

    fn open() -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("rindra-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let listener = UnixListener::bind(directory.path().join("status.sock"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            directory,
            listener,
            buffer: vec![0; MAX_REPLY_BYTES],
            next: Instant::now(),
        })
    }

    pub fn poll(&mut self, now: Instant, snapshot: impl FnOnce() -> Status) {
        if now < self.next {
            return;
        }
        let Ok((mut peer, _)) = self.listener.accept() else {
            return;
        };
        self.next = now + Duration::from_millis(50);
        if peer.set_nonblocking(true).is_err() {
            return;
        }
        let mut bytes = Cursor::new(self.buffer.as_mut_slice());
        if serde_json::to_writer(&mut bytes, &snapshot()).is_ok() {
            let length = bytes.position() as usize;
            // Close immediately on a full socket or a departing client. The
            // adapter rejects incomplete JSON and can request a fresh snapshot.
            let _ = peer.write_all(&self.buffer[..length]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::play::options::Options;
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    #[test]
    fn local_inspection_requires_explicit_opt_in() {
        let args = ["input", "--inspect", "--inspect"].map(String::from);
        assert!(!Options::parse(&args[..1]).unwrap().inspect);
        assert!(Inspection::start(false).is_none());
        assert!(Options::parse(&args[..2]).unwrap().inspect);
        assert!(Options::parse(&args).is_err());
    }

    fn snapshot() -> Status {
        Status {
            version: rindra_control::VERSION,
            sample_rate_hz: 48000,
            scenes: vec![vec![1]],
            mix: rindra_control::Mix {
                buses: vec![],
                sends: vec![],
            },
            midi: vec![],
            instruments: vec![],
            outputs: vec![],
            audio: None,
        }
    }

    #[test]
    fn inspection_is_private_lazy_and_does_not_wait_for_a_reader() {
        let mut server = Inspection::open().unwrap();
        let dir = server.directory.path();
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o077, 0);
        let path = dir.join("status.sock");
        let now = Instant::now();
        server.poll(now, || panic!("no reader"));
        let stalled = UnixStream::connect(&path).unwrap();
        server.poll(now, snapshot);
        let mut live = UnixStream::connect(&path).unwrap();
        server.poll(now, || panic!("too soon"));
        server.poll(now + Duration::from_millis(50), snapshot);
        let mut bytes = Vec::new();
        live.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        live.read_to_end(&mut bytes).unwrap();
        assert_eq!(serde_json::from_slice::<Status>(&bytes).unwrap().version, 1);
        drop(server);
        assert!(!path.exists());
        assert!(UnixStream::connect(path).is_err());
        drop(stalled);
    }
}
