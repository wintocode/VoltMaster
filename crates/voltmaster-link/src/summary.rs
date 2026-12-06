//! Reports derived only from complete held-note evidence, outside the audio callback.
use crate::musical::{HeldPoint, Settings, Status};
use voltmaster_core::discovery::musical_pitch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Severity {
    Green,
    Orange,
    Red,
}
impl Severity {
    pub fn classify(value: f64, green: f64, orange: f64) -> Self {
        if value.abs() <= green + 1e-9 {
            Self::Green
        } else if value.abs() <= orange + 1e-9 {
            Self::Orange
        } else {
            Self::Red
        }
    }
}
pub(crate) struct CalibrationSummary {
    pub offset: f64,
    pub irregularity: Option<f64>,
    pub accuracy: f64,
    pub midpoint: f64,
    pub pass: u16,
    pub settings: Settings,
    pub failed: bool,
    pub reference: Option<HeldPoint>,
}
impl CalibrationSummary {
    pub fn from_status(status: &Status) -> Option<Self> {
        if status.running {
            return None;
        }
        // A profile is authoritative on recall and retains original full-range
        // evidence after Quick Retune. New calibration clears that profile.
        let (settings, source, reference) = if let Some(p) = &status.profile {
            (p.settings, &p.points, p.retune)
        } else {
            (
                status.evidence_settings.unwrap_or(status.settings),
                &status.points,
                None,
            )
        };
        let pass = source.iter().map(|p| p.pass).max()?;
        let points: Vec<_> = source.iter().filter(|p| p.pass == pass).collect();
        if pass == 0
            || pass > settings.passes
            || points.len() != settings.grid.keys().count()
            || !points.iter().zip(settings.grid.keys()).all(|(p, key)| {
                p.key == key
                    && p.command.is_finite()
                    && p.low > 0.
                    && p.low <= p.centre
                    && p.centre <= p.high
                    && p.high.is_finite()
            })
        {
            return None;
        }
        let (lo, hi, _) = settings.grid.parts();
        let midpoint = (f64::from(lo) + f64::from(hi)) / 2.;
        let n = points.len() as f64;
        let mean_p = points.iter().map(|p| musical_pitch(p.centre)).sum::<f64>() / n;
        let mean_q = points.iter().map(|p| p.command).sum::<f64>() / n;
        let variance = points
            .iter()
            .map(|p| (musical_pitch(p.centre) - mean_p).powi(2))
            .sum::<f64>();
        let slope = points
            .iter()
            .map(|p| (musical_pitch(p.centre) - mean_p) * (p.command - mean_q))
            .sum::<f64>()
            / variance;
        if !slope.is_finite() || slope <= 0. {
            return None;
        }
        let at_midpoint = mean_q + slope * (midpoint - mean_p);
        let irregularity = (points.len() >= 3).then(|| {
            points
                .iter()
                .map(|p| {
                    (p.command - (mean_q + slope * (musical_pitch(p.centre) - mean_p))).abs() * 100.
                        / slope
                })
                .fold(0f64, f64::max)
        });
        let accuracy = points
            .iter()
            .map(|p| {
                let (a, b) = p.extremes();
                a.abs().max(b.abs())
            })
            .fold(0f64, f64::max);
        Some(Self {
            offset: (at_midpoint - midpoint) * 100.,
            irregularity,
            accuracy,
            midpoint,
            pass,
            settings,
            failed: status.profile.is_none() || points.iter().any(|p| !p.in_tolerance(settings)),
            reference,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::musical::{HeldPoint, Profile, Settings, Status};
    use voltmaster_core::{calibration::CalibrationGrid, correction::*};

    fn status(offset: f64, slope: f64, curve: f64, error: f64) -> Status {
        let settings = Settings::new(CalibrationGrid::new(48, 72, 12).unwrap(), 2., 8).unwrap();
        let hz = |p: f64| 440. * 2f64.powf((p - 69.) / 12.);
        let points = settings
            .grid
            .keys()
            .map(|key| {
                let p = f64::from(key);
                HeldPoint {
                    key,
                    pass: 1,
                    command: 60. + offset + slope * (p - 60.) + if key == 60 { curve } else { 0. },
                    centre: hz(p),
                    low: hz(p - error / 100.),
                    high: hz(p + error / 100.),
                }
            })
            .collect();
        Status {
            settings,
            points,
            ..Status::default()
        }
    }
    #[test]
    fn offset_scale_curvature_and_observed_extremes_are_distinct() {
        for offset in [-12., 0., 0.025, 12.] {
            let report = CalibrationSummary::from_status(&status(offset, 0.96, 0., 0.5)).unwrap();
            assert!((report.offset - offset * 100.).abs() < 1e-8);
            assert!(report.irregularity.unwrap() < 1e-8);
            assert!((report.accuracy - 0.5).abs() < 1e-8);
        }
        assert!(
            CalibrationSummary::from_status(&status(0., 1., 0.3, 0.5))
                .unwrap()
                .irregularity
                .unwrap()
                > 10.
        );
    }
    #[test]
    fn edits_do_not_reclassify_failed_or_partial_held_evidence() {
        let mut s = status(0., 1., 0., 3.);
        s.evidence_settings = Some(s.settings);
        s.settings.tolerance = 4.;
        let r = CalibrationSummary::from_status(&s).unwrap();
        assert!(r.failed);
        assert_eq!(r.settings.tolerance, 2.);
        s.points.pop();
        s.settings.grid = CalibrationGrid::new(48, 60, 12).unwrap();
        assert!(CalibrationSummary::from_status(&s).is_none());
    }

    #[test]
    fn a_solver_rejection_cannot_be_reported_as_success() {
        let s = status(0., 1., 0., 0.5);
        assert!(s.points.iter().all(|p| p.in_tolerance(s.settings)));
        assert!(CalibrationSummary::from_status(&s).unwrap().failed);
    }

    #[test]
    fn exact_light_boundaries_are_inclusive() {
        for (green, orange) in [(5., 50.), (2., 10.), (1.6, 2.)] {
            assert_eq!(Severity::classify(green, green, orange), Severity::Green);
            assert_eq!(
                Severity::classify(green + 0.001, green, orange),
                Severity::Orange
            );
            assert_eq!(Severity::classify(orange, green, orange), Severity::Orange);
            assert_eq!(
                Severity::classify(orange + 0.001, green, orange),
                Severity::Red
            );
        }
    }
    #[test]
    fn incomplete_invalid_and_two_point_evidence_are_handled() {
        let mut s = status(0., 1., 0., 3.);
        assert!(CalibrationSummary::from_status(&s).unwrap().failed);
        s.points.pop();
        assert!(CalibrationSummary::from_status(&s).is_none());
        s.settings.grid = CalibrationGrid::new(48, 60, 12).unwrap();
        assert!(
            CalibrationSummary::from_status(&s)
                .unwrap()
                .irregularity
                .is_none()
        );
        s.points[0].centre = f64::NAN;
        assert!(CalibrationSummary::from_status(&s).is_none());
    }
    #[test]
    fn recalled_and_retuned_summaries_identify_historical_evidence() {
        let mut s = status(0., 1., 0., 0.5);
        let commands: Vec<_> = s
            .points
            .iter()
            .map(|p| CommandPitch::new(p.command).unwrap())
            .collect();
        let curve =
            CorrectionCurve::from_knots(s.settings.grid, &commands, CommandRange::MIDI).unwrap();
        let profile = Profile::new(s.settings, curve, &s.points).unwrap();
        let mut reference = s.points[1];
        reference.command += 0.1;
        s.profile =
            Some(Profile::decode(&profile.with_retune(reference).unwrap().encode()).unwrap());
        let r = CalibrationSummary::from_status(&s).unwrap();
        assert!(r.reference.is_some());
        assert!((r.offset).abs() < 1e-8);
        s.running = true;
        assert!(CalibrationSummary::from_status(&s).is_none());
    }
}
