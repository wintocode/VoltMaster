//! Bounded single-producer, single-consumer queue of timestamped mono audio blocks.
use std::sync::atomic::{
    AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
pub const CHUNK: usize = 256;
const SLOTS: usize = 512;
pub struct Block {
    pub version: u64,
    pub command: u64,
    pub transition_frames: u32,
    pub first: u64,
    pub len: usize,
    pub samples: [f32; CHUNK],
}
#[derive(Default)]
struct Slot {
    version: AtomicU64,
    command: AtomicU64,
    transition_frames: AtomicU32,
    first: AtomicU64,
    len: AtomicUsize,
    data: Samples,
}
struct Samples([AtomicU32; CHUNK]);
impl Default for Samples {
    fn default() -> Self {
        Self(std::array::from_fn(|_| 0.into()))
    }
}
pub struct CaptureQueue {
    slots: Box<[Slot]>,
    write: AtomicUsize,
    read: AtomicUsize,
}
impl Default for CaptureQueue {
    fn default() -> Self {
        Self::new()
    }
}
impl CaptureQueue {
    pub fn new() -> Self {
        Self {
            slots: (0..SLOTS).map(|_| Slot::default()).collect(),
            write: 0.into(),
            read: 0.into(),
        }
    }
    /// One producer in process(). A dropped block leaves a sample-clock gap in the next capture.
    pub fn push(
        &self,
        version: u64,
        command: u64,
        transition_frames: u32,
        first: u64,
        len: usize,
        sample: impl Fn(usize) -> f32,
    ) -> bool {
        let write = self.write.load(Relaxed);
        if write.wrapping_sub(self.read.load(Acquire)) >= SLOTS {
            return false;
        }
        let slot = &self.slots[write % SLOTS];
        slot.version.store(version, Relaxed);
        slot.command.store(command, Relaxed);
        slot.transition_frames.store(transition_frames, Relaxed);
        slot.first.store(first, Relaxed);
        slot.len.store(len, Relaxed);
        for (i, v) in slot.data.0[..len].iter().enumerate() {
            v.store(sample(i).to_bits(), Relaxed);
        }
        self.write.store(write.wrapping_add(1), Release);
        true
    }
    pub fn pop(&self) -> Option<Block> {
        let read = self.read.load(Relaxed);
        if self.write.load(Acquire) == read {
            return None;
        }
        let slot = &self.slots[read % SLOTS];
        let len = slot.len.load(Relaxed);
        let mut block = Block {
            version: slot.version.load(Relaxed),
            command: slot.command.load(Relaxed),
            transition_frames: slot.transition_frames.load(Relaxed),
            first: slot.first.load(Relaxed),
            len,
            samples: [0.; CHUNK],
        };
        for (out, a) in block.samples[..len].iter_mut().zip(&slot.data.0) {
            *out = f32::from_bits(a.load(Relaxed));
        }
        self.read.store(read.wrapping_add(1), Release);
        Some(block)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_return_queue_preserves_previous_samples_and_exposes_the_gap() {
        let q = CaptureQueue::new();
        for i in 0..SLOTS {
            assert!(q.push(2, 7, 1, 7 + i as u64, 1, |_| i as f32));
        }
        assert!(!q.push(2, 7, 1, 7 + SLOTS as u64, 1, |_| -1.));
        assert_eq!(q.pop().unwrap().samples[0], 0.);
        assert!(q.push(4, 8 + SLOTS as u64, 1, 8 + SLOTS as u64, 1, |_| 0.25));
        for i in 1..SLOTS {
            let b = q.pop().unwrap();
            assert_eq!(
                (b.version, b.first, b.samples[0]),
                (2, 7 + i as u64, i as f32)
            );
        }
        let b = q.pop().unwrap();
        assert_eq!(
            (b.version, b.command, b.first, b.samples[0]),
            (4, 8 + SLOTS as u64, 8 + SLOTS as u64, 0.25)
        );
        assert!(q.pop().is_none());
    }
}
