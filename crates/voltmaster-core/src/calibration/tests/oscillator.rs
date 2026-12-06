use super::*;
use crate::{AcquisitionFailure, Hertz, Measurement};

pub(super) fn settings(low: u8, high: u8, step: u8, tol: f64, passes: u16) -> CalibrationSettings {
    CalibrationSettings::new(
        CalibrationGrid::new(low, high, step).unwrap(),
        OutputBounds::new(-0.5, 0.5).unwrap(),
        tol,
        passes,
    )
    .unwrap()
}

pub(super) fn scale(zero: f64, slope: f64) -> NominalScale {
    NominalScale::new(zero, slope).unwrap()
}

pub(super) fn started(
    low: u8,
    high: u8,
    step: u8,
    tolerance: f64,
    budget: u16,
    zero: f64,
    slope: f64,
) -> Calibration {
    let mut engine = Calibration::default();
    engine
        .start(
            settings(low, high, step, tolerance, budget),
            scale(zero, slope),
            CalibrationMode::Calibrate,
        )
        .unwrap();
    engine
}

pub(super) fn band(pitch: f64, low_cents: f64, high_cents: f64) -> Measurement {
    let hz = |pitch: f64| Hertz(440. * 2_f64.powf((pitch - 69.) / 12.));
    Measurement {
        centre: hz(pitch),
        low: hz(pitch + low_cents / 100.),
        high: hz(pitch + high_cents / 100.),
        observations: 6,
        first_frame: 0,
        end_frame: 48_000,
    }
}

pub(super) fn measured(pitch: f64) -> Result<Measurement, AcquisitionFailure> {
    Ok(band(pitch, 0., 0.))
}

pub(super) fn drive(
    engine: &mut Calibration,
    mut oscillator: impl FnMut(Trial) -> Result<Measurement, AcquisitionFailure>,
) {
    let mut count = 0;
    while let Some(trial) = engine.action() {
        count += 1;
        assert!(count <= 1024, "run did not terminate");
        engine.observe(trial.id, oscillator(trial));
    }
}
