#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationConfigError {
    Grid,
    OutputBounds,
    Tolerance,
    PassLimit,
    Pitch,
    Table,
    NominalScale,
    NoActiveCalibration,
}

/// Provisional pitch at zero output and musical semitones per digital unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NominalScale {
    pub(super) at_zero: f64,
    pub(super) slope: f64,
}

impl NominalScale {
    pub fn new(at_zero: f64, semitones_per_unit: f64) -> Result<Self, CalibrationConfigError> {
        if !at_zero.is_finite() || !semitones_per_unit.is_finite() || semitones_per_unit <= 0. {
            return Err(CalibrationConfigError::NominalScale);
        }
        Ok(Self {
            at_zero,
            slope: semitones_per_unit,
        })
    }
}

/// A pitch in equal-tempered semitones, with MIDI 69 at 440 Hz.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MusicalPitch(pub(super) f64);

impl MusicalPitch {
    pub fn new(semitones: f64) -> Result<Self, CalibrationConfigError> {
        semitones
            .is_finite()
            .then_some(Self(semitones))
            .ok_or(CalibrationConfigError::Pitch)
    }

    pub fn semitones(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DigitalOutput(pub(super) f32);

impl DigitalOutput {
    pub fn get(self) -> f32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Cents(pub(super) f64);

impl Cents {
    pub fn get(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalibrationGrid {
    pub(super) low: u8,
    pub(super) high: u8,
    pub(super) step: u8,
}

impl CalibrationGrid {
    pub fn new(low: u8, high: u8, step: u8) -> Result<Self, CalibrationConfigError> {
        if high > 127 || low >= high || step == 0 || !(high - low).is_multiple_of(step) {
            return Err(CalibrationConfigError::Grid);
        }
        Ok(Self { low, high, step })
    }

    pub fn keys(self) -> impl Iterator<Item = u8> {
        (self.low..=self.high).step_by(usize::from(self.step))
    }
    pub fn parts(self) -> (u8, u8, u8) {
        (self.low, self.high, self.step)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputBounds {
    pub(super) low: f32,
    pub(super) high: f32,
}

impl OutputBounds {
    pub fn new(low: f32, high: f32) -> Result<Self, CalibrationConfigError> {
        if !(-1.0..=0.).contains(&low) || !(0.0..=1.).contains(&high) || low >= high {
            return Err(CalibrationConfigError::OutputBounds);
        }
        Ok(Self { low, high })
    }

    pub fn limits(self) -> (f32, f32) {
        (self.low, self.high)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationSettings {
    pub(super) grid: CalibrationGrid,
    pub(super) bounds: OutputBounds,
    pub(super) tolerance: Cents,
    pub(super) max_passes: u16,
}

impl CalibrationSettings {
    pub fn new(
        grid: CalibrationGrid,
        bounds: OutputBounds,
        tolerance_cents: f64,
        max_passes: u16,
    ) -> Result<Self, CalibrationConfigError> {
        if !tolerance_cents.is_finite() || tolerance_cents <= 0. {
            return Err(CalibrationConfigError::Tolerance);
        }
        if max_passes == 0 {
            return Err(CalibrationConfigError::PassLimit);
        }
        Ok(Self {
            grid,
            bounds,
            tolerance: Cents(tolerance_cents),
            max_passes,
        })
    }

    pub fn grid(self) -> CalibrationGrid {
        self.grid
    }
    pub fn bounds(self) -> OutputBounds {
        self.bounds
    }
    pub fn tolerance(self) -> Cents {
        self.tolerance
    }
    pub fn max_passes(self) -> u16 {
        self.max_passes
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationTable {
    grid: CalibrationGrid,
    // A complete MIDI grid fits inline and can be replaced on an audio-block boundary.
    outputs: [DigitalOutput; 128],
}

impl CalibrationTable {
    pub fn from_outputs(
        grid: CalibrationGrid,
        bounds: OutputBounds,
        outputs: &[f32],
    ) -> Result<Self, CalibrationConfigError> {
        if outputs.len() != grid.keys().count()
            || outputs
                .iter()
                .any(|x| !(bounds.low..=bounds.high).contains(x))
            || outputs.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(CalibrationConfigError::Table);
        }
        let mut stored = [DigitalOutput(0.); 128];
        for (slot, &value) in stored.iter_mut().zip(outputs) {
            *slot = DigitalOutput(value);
        }
        Ok(Self {
            grid,
            outputs: stored,
        })
    }

    pub fn grid(&self) -> CalibrationGrid {
        self.grid
    }
    pub fn outputs(&self) -> &[DigitalOutput] {
        &self.outputs[..usize::from((self.grid.high - self.grid.low) / self.grid.step) + 1]
    }

    /// Interpolate between measured keys. A request beyond either endpoint holds that endpoint.
    pub fn output_at(&self, pitch: MusicalPitch) -> DigitalOutput {
        let key = pitch.0.clamp(self.grid.low.into(), self.grid.high.into());
        let index = (key - f64::from(self.grid.low)) / f64::from(self.grid.step);
        let left = index as usize;
        if index == left as f64 {
            return self.outputs[left];
        }
        let u0 = f64::from(self.outputs[left].0);
        let u1 = f64::from(self.outputs[left + 1].0);
        DigitalOutput((u0 + (index - left as f64) * (u1 - u0)) as f32)
    }
}
