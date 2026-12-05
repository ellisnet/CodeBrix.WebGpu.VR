//! A single-producer, single-consumer ring of samples, lock-free and without
//! `unsafe`: each slot is an atomic holding the bits of an `f32`. The audio
//! thread writes the copy of its output ("tee") into it; the reader drains it
//! on another thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

#[derive(Debug)]
struct Ring {
    slots: Box<[AtomicU32]>,
    /// Total samples ever written (only the writer stores it).
    head: AtomicUsize,
    /// Total samples ever read (only the reader stores it).
    tail: AtomicUsize,
    /// Samples dropped because the ring was full.
    dropped: AtomicU64,
}

/// The writing end (owned by the audio thread).
#[derive(Debug)]
pub(crate) struct TeeWriter {
    ring: Arc<Ring>,
}

/// The reading end of the copy of the output: interleaved stereo samples in
/// the order they were sent to the server. Obtained from
/// [`crate::AudioEngine::take_tee`].
#[derive(Debug)]
pub struct TeeReader {
    ring: Arc<Ring>,
}

/// A connected writer and reader with room for `capacity` samples.
pub(crate) fn tee_pair(capacity: usize) -> (TeeWriter, TeeReader) {
    let slots: Vec<AtomicU32> = (0..capacity.max(2)).map(|_| AtomicU32::new(0)).collect();
    let ring = Arc::new(Ring {
        slots: slots.into_boxed_slice(),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        dropped: AtomicU64::new(0),
    });
    (TeeWriter { ring: ring.clone() }, TeeReader { ring })
}

impl TeeWriter {
    /// Appends samples; what does not fit is dropped (and counted).
    pub fn write(&self, samples: &[f32]) {
        let r = &self.ring;
        let cap = r.slots.len();
        let head = r.head.load(Ordering::Relaxed);
        let tail = r.tail.load(Ordering::Acquire);
        let free = cap - (head - tail);
        let n = samples.len().min(free);
        for (i, &s) in samples[..n].iter().enumerate() {
            r.slots[(head + i) % cap].store(s.to_bits(), Ordering::Relaxed);
        }
        r.head.store(head + n, Ordering::Release);
        if n < samples.len() {
            r.dropped
                .fetch_add((samples.len() - n) as u64, Ordering::Relaxed);
        }
    }
}

impl TeeReader {
    /// Moves everything available into `out` (appending); returns how many
    /// samples were added.
    pub fn read_into(&self, out: &mut Vec<f32>) -> usize {
        let r = &self.ring;
        let cap = r.slots.len();
        let tail = r.tail.load(Ordering::Relaxed);
        let head = r.head.load(Ordering::Acquire);
        let n = head - tail;
        out.reserve(n);
        for i in 0..n {
            out.push(f32::from_bits(
                r.slots[(tail + i) % cap].load(Ordering::Relaxed),
            ));
        }
        r.tail.store(tail + n, Ordering::Release);
        n
    }

    /// Samples lost so far because the reader did not keep up.
    pub fn dropped(&self) -> u64 {
        self.ring.dropped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_passes_samples_in_order_and_counts_overflow() {
        let (w, r) = tee_pair(8);
        w.write(&[1.0, 2.0, 3.0]);
        let mut v = Vec::new();
        assert_eq!(r.read_into(&mut v), 3);
        w.write(&[4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0]);
        r.read_into(&mut v);
        assert_eq!(
            v,
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0]
        );
        assert_eq!(r.dropped(), 2);
    }
}
