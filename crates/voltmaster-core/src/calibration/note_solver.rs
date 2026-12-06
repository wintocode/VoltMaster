//! Adapt the existing robust solver to absolute note commands. Its private
//! numerical coordinate is the fraction of the allowed command interval.
use crate::{AcquisitionFailure, Measurement, calibration::*, correction::*};

#[derive(Clone, Copy, Debug)]
pub struct NoteTrial {
    pub id: TrialId,
    pub pass: u16,
    pub key: u8,
    pub command: CommandPitch,
}
pub struct NoteVerification {
    limits: CommandRange,
    solver: Calibration,
}
impl NoteVerification {
    pub fn new(
        seed: &CorrectionCurve,
        limits: CommandRange,
        tolerance: f64,
        passes: u16,
    ) -> Result<Self, CalibrationConfigError> {
        let (low, high) = limits.ends();
        let unit = OutputBounds::new(0., 1.)?;
        let coordinates: Vec<_> = seed
            .knots()
            .iter()
            .map(|q| ((q.get() - low) / (high - low)) as f32)
            .collect();
        let table = CalibrationTable::from_outputs(seed.grid(), unit, &coordinates)?;
        let mut solver = Calibration::from_table(table);
        solver.start(
            CalibrationSettings::new(seed.grid(), unit, tolerance, passes)?,
            NominalScale::new(low, high - low)?,
            CalibrationMode::Recalibrate,
        )?;
        Ok(Self { limits, solver })
    }
    fn command(&self, unit: DigitalOutput) -> CommandPitch {
        let (low, high) = self.limits.ends();
        self.limits
            .clamp(low + f64::from(unit.get()) * (high - low))
            .expect("solver coordinate is validated")
    }
    pub fn next_trial(&self) -> Option<NoteTrial> {
        self.solver.action().map(|t| NoteTrial {
            id: t.id,
            pass: t.pass,
            key: t.key,
            command: self.command(t.output),
        })
    }
    pub fn observe(&mut self, id: TrialId, value: Result<Measurement, AcquisitionFailure>) {
        self.solver.observe(id, value);
    }
    pub fn cancel(&mut self) {
        self.solver.cancel();
    }
    pub fn outcome(&self) -> RunOutcome {
        self.solver.report().expect("started solver").outcome
    }
    pub fn verified_curve(&self) -> Option<CorrectionCurve> {
        let table = self.solver.active_table()?;
        let knots: Vec<_> = table.outputs().iter().map(|x| self.command(*x)).collect();
        CorrectionCurve::from_knots(table.grid(), &knots, self.limits).ok()
    }
}
