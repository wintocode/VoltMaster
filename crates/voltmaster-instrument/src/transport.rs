//! Single-writer publications to the audio thread, and a bounded mono return queue.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use voltmaster_core::calibration::{CalibrationGrid, CalibrationTable, OutputBounds};

// Keeping the 128-key table inline makes each audio-thread replacement allocation-free.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Mode {
    Idle,
    Trial { token: u64, output: f32 },
    Play(CalibrationTable),
}
pub(crate) struct Publication {
    sequence: AtomicU64,
    token: AtomicU64,
    mode: AtomicU32,
    output: AtomicU32,
    grid: AtomicU32,
    values: [AtomicU32; 128],
}
impl Default for Publication {
    fn default() -> Self {
        Self {
            sequence: 0.into(),
            token: 0.into(),
            mode: 0.into(),
            output: 0.into(),
            grid: 0.into(),
            values: std::array::from_fn(|_| 0.into()),
        }
    }
}
impl Publication {
    pub fn version(&self) -> u64 {
        self.sequence.load(SeqCst)
    }
    /// Called under the controller's single writer lock. Readers make one bounded attempt.
    pub fn publish(&self, mode: Mode) -> u64 {
        self.sequence.fetch_add(1, SeqCst);
        match mode {
            Mode::Idle => self.mode.store(0, SeqCst),
            Mode::Trial { token, output } => {
                self.token.store(token, SeqCst);
                self.output.store(output.to_bits(), SeqCst);
                self.mode.store(1, SeqCst);
            }
            Mode::Play(table) => {
                let (lo, hi, step) = table.grid().parts();
                self.grid
                    .store(u32::from_le_bytes([lo, hi, step, 0]), SeqCst);
                for (v, out) in self.values.iter().zip(table.outputs()) {
                    v.store(out.get().to_bits(), SeqCst);
                }
                self.mode.store(2, SeqCst);
            }
        }
        self.sequence.fetch_add(1, SeqCst) + 1
    }
    pub fn read(&self, version: u64) -> Option<Mode> {
        if version % 2 == 1 {
            return None;
        }
        let mode = match self.mode.load(SeqCst) {
            1 => Mode::Trial {
                token: self.token.load(SeqCst),
                output: f32::from_bits(self.output.load(SeqCst)),
            },
            2 => {
                let [lo, hi, step, _] = self.grid.load(SeqCst).to_le_bytes();
                let grid = CalibrationGrid::new(lo, hi, step).ok()?;
                let mut values = [0.; 128];
                let len = grid.keys().count();
                for (out, v) in values[..len].iter_mut().zip(&self.values) {
                    *out = f32::from_bits(v.load(SeqCst));
                }
                Mode::Play(
                    CalibrationTable::from_outputs(
                        grid,
                        OutputBounds::new(-1., 1.).unwrap(),
                        &values[..len],
                    )
                    .ok()?,
                )
            }
            _ => Mode::Idle,
        };
        (self.version() == version).then_some(mode)
    }
}

pub(crate) use voltmaster_core::capture::{CHUNK, CaptureQueue};
