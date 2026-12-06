//! Worker-side calibration of musical pitch against normalised digital output.
mod solver;
mod table;
use crate::{AcquisitionFailure, Hertz, Measurement, PitchIssue};
use solver::{Fit, initial_commands};
use std::sync::atomic::{AtomicU64, Ordering};
pub use table::*;

const CENTS_ROUNDOFF: f64 = 1e-9;
// Worker-side IDs also distinguish instances replaced by an explicit profile load.
static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

fn inclusive_margin(tolerance: Cents) -> f64 {
    tolerance.0 + CENTS_ROUNDOFF.min(tolerance.0 * 1e-8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationMode {
    Calibrate,
    Recalibrate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrialId {
    run: u64,
    ordinal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    pub id: TrialId,
    pub pass: u16,
    pub key: u8,
    pub output: DigitalOutput,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalibrationFailure {
    UnsupportedResponse,
    NoProgress,
    PassLimit,
    Measurement(AcquisitionFailure),
    Unreachable { key: u8, limit: DigitalOutput },
    Cancelled,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RunOutcome {
    Running,
    Succeeded,
    Failed(CalibrationFailure),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointResult {
    pub trial: Trial,
    pub evidence: Result<Measurement, AcquisitionFailure>,
    /// Positive means that the oscillator sounded sharp.
    pub centre_error: Option<Cents>,
    pub in_tolerance: bool,
}

fn pitch(hz: Hertz) -> f64 {
    69. + 12. * (hz.get() / 440.).log2()
}

fn edge_error(key: u8, m: Measurement) -> Cents {
    let note = f64::from(key);
    Cents(
        100. * (pitch(m.low) - note)
            .abs()
            .max((pitch(m.high) - note).abs()),
    )
}

impl PointResult {
    fn new(
        trial: Trial,
        evidence: Result<Measurement, AcquisitionFailure>,
        tolerance: Cents,
    ) -> Self {
        let margin = inclusive_margin(tolerance);
        let evidence = evidence.and_then(|m| {
            if m.first_frame >= m.end_frame || m.observations < 2 {
                Err(AcquisitionFailure::InvalidInterval)
            } else if [m.low, m.centre, m.high]
                .iter()
                .any(|hz| !hz.get().is_finite() || hz.get() <= 0.)
            {
                Err(AcquisitionFailure::Signal(PitchIssue::NonFinite))
            } else if m.low > m.centre || m.centre > m.high {
                Err(AcquisitionFailure::Signal(PitchIssue::Ambiguous))
            } else if m.spread_cents() > 2. * margin {
                Err(AcquisitionFailure::Unstable(m))
            } else {
                Ok(m)
            }
        });
        let error = |hz| (pitch(hz) - f64::from(trial.key)) * 100.;
        let observed = match evidence {
            Ok(m) | Err(AcquisitionFailure::Unstable(m)) => Some(m),
            _ => None,
        };
        let in_tolerance = evidence.is_ok_and(|m| edge_error(trial.key, m).0 <= margin);
        Self {
            trial,
            evidence,
            centre_error: observed.map(|m| Cents(error(m.centre))),
            in_tolerance,
        }
    }

    fn beyond_limit(&self, settings: CalibrationSettings) -> bool {
        if self.in_tolerance {
            return false;
        }
        let Ok(m) = self.evidence else { return false };
        let note = f64::from(self.trial.key);
        let limit = inclusive_margin(settings.tolerance);
        (self.trial.output.0 == settings.bounds.low && (pitch(m.high) - note) * 100. > limit)
            || (self.trial.output.0 == settings.bounds.high
                && (pitch(m.low) - note) * 100. < -limit)
    }
}

#[derive(Debug, Clone)]
pub struct CalibrationReport {
    pub settings: CalibrationSettings,
    pub mode: CalibrationMode,
    pub trials: Vec<PointResult>,
    pub outcome: RunOutcome,
}

impl CalibrationReport {
    /// Largest absolute error at either observed extreme in the successful final sweep.
    pub fn verified_worst_error(&self) -> Option<Cents> {
        if self.outcome != RunOutcome::Succeeded {
            return None;
        }
        let last_pass = self.trials.last()?.trial.pass;
        self.trials
            .iter()
            .rev()
            .take_while(|p| p.trial.pass == last_pass)
            .filter_map(|p| p.evidence.ok().map(|m| edge_error(p.trial.key, m)))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }
}

struct Run {
    id: u64,
    pass: u16,
    index: usize,
    keys: Vec<u8>,
    outputs: Vec<f32>,
    applied_global_fit: bool,
    retried_response: bool,
}

/// Drive on the measurement worker. Each result must carry its originating trial ID.
#[derive(Default)]
pub struct Calibration {
    run: Option<Run>,
    active: Option<CalibrationTable>,
    report: Option<CalibrationReport>,
}

impl Calibration {
    /// Initialise an idle controller with an already validated calibration.
    pub fn from_table(table: CalibrationTable) -> Self {
        Self {
            active: Some(table),
            ..Self::default()
        }
    }

    pub fn start(
        &mut self,
        settings: CalibrationSettings,
        nominal: NominalScale,
        mode: CalibrationMode,
    ) -> Result<(), CalibrationConfigError> {
        let seed = match mode {
            CalibrationMode::Calibrate => None,
            CalibrationMode::Recalibrate => Some(
                self.active
                    .as_ref()
                    .ok_or(CalibrationConfigError::NoActiveCalibration)?,
            ),
        };
        let keys: Vec<_> = settings.grid.keys().collect();
        let outputs = initial_commands(&keys, settings.bounds, nominal, seed);
        self.active = None;
        self.report = Some(CalibrationReport {
            settings,
            mode,
            trials: Vec::new(),
            outcome: RunOutcome::Running,
        });
        if let Some(outputs) = outputs {
            self.run = Some(Run {
                id: NEXT_RUN.fetch_add(1, Ordering::Relaxed),
                pass: 1,
                index: 0,
                keys,
                outputs,
                applied_global_fit: false,
                retried_response: false,
            });
        } else {
            self.finish(RunOutcome::Failed(CalibrationFailure::NoProgress));
        }
        Ok(())
    }

    pub fn action(&self) -> Option<Trial> {
        let run = self.run.as_ref()?;
        let ordinal = u32::from(run.pass - 1) * run.keys.len() as u32 + run.index as u32;
        Some(Trial {
            id: TrialId {
                run: run.id,
                ordinal,
            },
            pass: run.pass,
            key: run.keys[run.index],
            output: DigitalOutput(run.outputs[run.index]),
        })
    }

    /// Digital output currently owned by the calibration operation.
    pub fn output(&self) -> DigitalOutput {
        self.action()
            .map_or(DigitalOutput(0.), |trial| trial.output)
    }

    pub fn active_table(&self) -> Option<&CalibrationTable> {
        self.active.as_ref()
    }
    pub fn report(&self) -> Option<&CalibrationReport> {
        self.report.as_ref()
    }

    pub fn cancel(&mut self) {
        if self.run.is_some() {
            self.finish(RunOutcome::Failed(CalibrationFailure::Cancelled));
        }
    }

    /// A processing interruption invalidates an in-flight capture. A completed table survives.
    pub fn interrupt(&mut self) {
        if self.run.is_some() {
            self.interrupt_unpublished();
        }
    }

    /// The host stopped the run before its final result could reach the audio thread.
    pub fn interrupt_unpublished(&mut self) {
        if self.report.is_some() {
            self.active = None;
            self.finish(RunOutcome::Failed(CalibrationFailure::Interrupted));
        }
    }

    pub fn observe(&mut self, id: TrialId, evidence: Result<Measurement, AcquisitionFailure>) {
        let Some(trial) = self.action().filter(|t| t.id == id) else {
            return;
        };
        let run = self.run.as_mut().unwrap();
        let report = self.report.as_mut().unwrap();
        let point = PointResult::new(trial, evidence, report.settings.tolerance);
        report.trials.push(point);
        if let Err(issue) = point.evidence {
            // A point with uncertain periodicity can benefit from a different command.
            let uncertain = matches!(
                issue,
                AcquisitionFailure::Signal(
                    PitchIssue::Ambiguous | PitchIssue::Aperiodic | PitchIssue::TooShort
                )
            );
            let repeated = report
                .trials
                .len()
                .checked_sub(run.keys.len() + 1)
                .is_some_and(|i| report.trials[i].evidence.is_err());
            if !uncertain || repeated || run.pass == report.settings.max_passes {
                self.finish(RunOutcome::Failed(CalibrationFailure::Measurement(issue)));
                return;
            }
        }
        run.index += 1;
        if run.index < run.keys.len() {
            return;
        }
        match run.after_sweep(report) {
            Ok(Some(next)) => {
                run.outputs = next;
                run.index = 0;
                run.pass += 1;
            }
            Ok(None) => {
                self.active = Some(
                    CalibrationTable::from_outputs(
                        report.settings.grid,
                        report.settings.bounds,
                        &run.outputs,
                    )
                    .expect("run outputs were checked before measurement"),
                );
                self.finish(RunOutcome::Succeeded);
            }
            Err(reason) => self.finish(RunOutcome::Failed(reason)),
        }
    }

    fn finish(&mut self, outcome: RunOutcome) {
        self.run = None;
        self.report.as_mut().unwrap().outcome = outcome;
    }
}

impl Run {
    /// None means that every command in the sweep was measured in tolerance.
    fn after_sweep(
        &mut self,
        report: &CalibrationReport,
    ) -> Result<Option<Vec<f32>>, CalibrationFailure> {
        let settings = report.settings;
        let sweep = &report.trials[report.trials.len() - self.keys.len()..];
        let fit = Fit::from_sweep(sweep);
        if fit.is_some() && sweep.iter().all(|p| p.in_tolerance) {
            return Ok(None);
        }
        let Some(fit) = fit else {
            if self.retried_response || self.pass == settings.max_passes {
                return Err(CalibrationFailure::UnsupportedResponse);
            }
            self.retried_response = true;
            return solver::retry_commands(self.keys.len(), settings.bounds, &self.outputs)
                .map(Some)
                .ok_or(CalibrationFailure::NoProgress);
        };
        let previous = report.trials[..report.trials.len() - sweep.len()]
            .chunks_exact(sweep.len())
            .next_back();
        let mut confirm_limit = false;
        for (i, p) in sweep
            .iter()
            .enumerate()
            .filter(|(_, p)| p.beyond_limit(settings))
        {
            if previous
                .is_some_and(|s| s[i].trial.output == p.trial.output && s[i].beyond_limit(settings))
            {
                return Err(CalibrationFailure::Unreachable {
                    key: p.trial.key,
                    limit: p.trial.output,
                });
            }
            confirm_limit = true;
        }
        if self.pass >= settings.max_passes {
            return Err(CalibrationFailure::PassLimit);
        }
        let local = self.applied_global_fit;
        let mut candidates = if local {
            solver::local_candidates(sweep, previous, fit, settings)?
        } else {
            self.applied_global_fit = true;
            solver::global_candidates(sweep, fit, report.mode)
        };
        for (out, point) in candidates.iter_mut().zip(sweep) {
            if point.beyond_limit(settings) {
                *out = f64::from(point.trial.output.0);
            }
        }
        let next =
            solver::ordered(&candidates, settings.bounds).ok_or(CalibrationFailure::NoProgress)?;
        if next == self.outputs
            && local
            && !confirm_limit
            && sweep.iter().all(|p| p.evidence.is_ok())
        {
            return Err(CalibrationFailure::NoProgress);
        }
        Ok(Some(next))
    }
}

#[cfg(test)]
mod tests;
