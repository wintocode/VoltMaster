//! Inverse of a measured musical response. Both axes use fractional MIDI notes.
use crate::calibration::{CalibrationConfigError, CalibrationGrid, MusicalPitch};

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct CommandPitch(f64);
impl CommandPitch {
    pub fn new(value: f64) -> Result<Self, CalibrationConfigError> {
        (0.0..=127.0)
            .contains(&value)
            .then_some(Self(value))
            .ok_or(CalibrationConfigError::Pitch)
    }
    pub fn get(self) -> f64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandRange {
    low: f64,
    high: f64,
}
impl CommandRange {
    pub const MIDI: Self = Self {
        low: 0.,
        high: 127.,
    };
    pub fn new(low: f64, high: f64) -> Result<Self, CalibrationConfigError> {
        if !low.is_finite() || !high.is_finite() || low.max(0.) >= high.min(127.) {
            return Err(CalibrationConfigError::Pitch);
        }
        Ok(Self {
            low: low.max(0.),
            high: high.min(127.),
        })
    }
    pub fn ends(self) -> (f64, f64) {
        (self.low, self.high)
    }
    pub fn clamp(self, x: f64) -> Result<CommandPitch, CalibrationConfigError> {
        CommandPitch::new(x.clamp(self.low, self.high))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionCurve {
    grid: CalibrationGrid,
    limits: CommandRange,
    commands: [CommandPitch; 128],
}
impl CorrectionCurve {
    pub fn from_knots(
        grid: CalibrationGrid,
        values: &[CommandPitch],
        limits: CommandRange,
    ) -> Result<Self, CalibrationConfigError> {
        if values.len() != grid.keys().count()
            || values.windows(2).any(|s| s[0] >= s[1])
            || values
                .iter()
                .any(|v| !(limits.low..=limits.high).contains(&v.0))
        {
            return Err(CalibrationConfigError::Table);
        }
        let mut commands = [CommandPitch(0.); 128];
        commands[..values.len()].copy_from_slice(values);
        Ok(Self {
            grid,
            limits,
            commands,
        })
    }
    pub fn grid(&self) -> CalibrationGrid {
        self.grid
    }
    pub fn knots(&self) -> &[CommandPitch] {
        &self.commands[..self.grid.keys().count()]
    }
    pub fn limits(&self) -> CommandRange {
        self.limits
    }
    pub fn command_for(&self, target: MusicalPitch) -> CommandPitch {
        let (low, _, step) = self.grid.parts();
        let position = (target.semitones() - f64::from(low)) / f64::from(step);
        let segment = position.floor().clamp(0., (self.knots().len() - 2) as f64) as usize;
        let first = self.commands[segment].0;
        let second = self.commands[segment + 1].0;
        self.limits
            .clamp(first + (position - segment as f64) * (second - first))
            .expect("validated finite curve and musical pitch")
    }
}
