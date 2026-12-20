//! One preallocated ring per capture attempt. Neither callback waits for the other.
use super::super::MAX_FRAMES;
use cpal::{FromSample, Sample, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

type Stereo = [f32; 2];

#[derive(Default)]
pub(super) struct Status {
    pub failed: AtomicBool,
    pub frames: AtomicUsize,
    pub quantum: AtomicUsize,
    pub gaps: AtomicUsize,
    pub xruns: AtomicUsize,
    reset: AtomicBool,
}

impl Status {
    pub fn fail(&self) {
        self.failed.store(true, Ordering::Release);
    }

    pub fn reset(&self) {
        self.reset.store(true, Ordering::Release);
    }
}

pub(super) struct Writer {
    tx: Producer<Stereo>,
    status: Arc<Status>,
    channels: usize,
    left: usize,
    right: usize,
}

pub(super) struct Reader {
    rx: Consumer<Stereo>,
    status: Arc<Status>,
    primed: bool,
}

pub(super) fn channel(channels: usize, first: usize) -> (Writer, Reader, Arc<Status>) {
    let (tx, rx) = RingBuffer::new(4 * MAX_FRAMES);
    let status = Arc::new(Status::default());
    let writer = Writer {
        tx,
        status: status.clone(),
        channels,
        left: first,
        right: if channels == 1 { first } else { first + 1 },
    };
    let reader = Reader {
        rx,
        status: status.clone(),
        primed: false,
    };
    (writer, reader, status)
}

impl Writer {
    pub fn capture<T: SizedSample>(&mut self, data: &[T])
    where
        f32: FromSample<T>,
    {
        let frames = data.len() / self.channels;
        if !data.len().is_multiple_of(self.channels) || frames > MAX_FRAMES {
            self.status.fail();
            return;
        }
        if frames == 0 || self.status.failed.load(Ordering::Acquire) {
            return;
        }
        self.status.quantum.store(frames, Ordering::Relaxed);
        self.status.frames.fetch_add(frames, Ordering::Release);
        let Ok(chunk) = self.tx.write_chunk_uninit(frames) else {
            self.status.reset();
            return;
        };
        chunk.fill_from_iter(data.chunks_exact(self.channels).map(|frame| {
            let l = f32::from_sample(frame[self.left]);
            let r = f32::from_sample(frame[self.right]);
            if l.is_finite() && r.is_finite() {
                [l, r]
            } else {
                [0.0; 2]
            }
        }));
    }
}

impl Reader {
    // Reserve one callback of slack for skew in callback order. Re-prime
    // after gaps and trim old audio if the input clock pulls ahead.
    pub fn read(&mut self, out: &mut [Stereo]) -> bool {
        if self.status.failed.load(Ordering::Acquire) || self.rx.is_abandoned() {
            return false;
        }
        let frames = out.len();
        let reset = self.status.reset.swap(false, Ordering::AcqRel);
        let available = self.rx.slots();
        let quantum = frames.max(self.status.quantum.load(Ordering::Relaxed));
        if reset || (self.primed && available < frames) {
            self.rx.read_chunk(available).unwrap().commit_all();
            self.primed = false;
            self.status.gaps.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        if !self.primed && available < frames + quantum {
            return false;
        }
        if available > frames + 2 * quantum {
            self.rx
                .read_chunk(available - frames - quantum)
                .unwrap()
                .commit_all();
            self.status.gaps.fetch_add(1, Ordering::Relaxed);
        }
        self.primed = true;
        self.rx.pop_entire_slice(out).is_ok() && !self.status.failed.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_selection_and_variable_blocks_preserve_order_until_a_gap() {
        let (mut writer, mut reader, status) = channel(4, 2);
        let mut out = [[0.0; 2]; 3];
        let mut next = 0;
        let mut write = |n| {
            let mut data = vec![];
            for _ in 0..n {
                next += 1;
                data.extend([9.0, 8.0, next as f32, -(next as f32)]);
            }
            writer.capture(&data);
        };
        write(4);
        assert!(!reader.read(&mut out));
        write(4);
        assert!(reader.read(&mut out));
        assert_eq!(out, [[1., -1.], [2., -2.], [3., -3.]]);
        assert!(reader.read(&mut out));
        assert_eq!(out[2], [6., -6.]);
        assert!(!reader.read(&mut out));
        write(3);
        assert!(!reader.read(&mut out));
        write(3);
        assert!(reader.read(&mut out));
        assert_eq!(out[0], [9., -9.]);
        assert_eq!(status.gaps.load(Ordering::Relaxed), 1);
        status.fail();
        assert!(!reader.read(&mut out));
    }

    #[test]
    fn mono_conversion_overflow_and_backlog_never_replay_stale_frames() {
        let (mut writer, mut reader, status) = channel(1, 0);
        for _ in 0..5 {
            writer.capture(&[i16::MAX; MAX_FRAMES]);
        }
        let mut out = [[0.0; 2]; 2];
        assert!(!reader.read(&mut out));
        for i in 1..=5 {
            writer.capture(&[i * 4096i16; 2]);
        }
        assert!(reader.read(&mut out));
        assert_eq!(out, [[0.5; 2]; 2]);
        assert_eq!(status.gaps.load(Ordering::Relaxed), 2);
        drop(writer);
        assert!(!reader.read(&mut out));
    }

    #[test]
    fn corrupt_samples_and_invalid_input_sizes_are_isolated() {
        let (mut writer, mut reader, status) = channel(2, 0);
        writer.capture(&[f32::NAN, 0.5, 1., f32::INFINITY]);
        writer.capture(&[0.1f32; 4]);
        let mut out = [[1.0; 2]; 2];
        assert!(reader.read(&mut out));
        assert_eq!(out, [[0.0; 2]; 2]);
        writer.capture(&[0.2f32; 3]);
        assert!(status.failed.load(Ordering::Acquire));
        assert!(!reader.read(&mut out));
    }
}
