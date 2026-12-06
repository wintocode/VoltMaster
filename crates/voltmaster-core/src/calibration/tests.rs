use super::*;
mod oscillator;
use crate::{AcquisitionFailure, PitchIssue};
use oscillator::*;

#[test]
fn grid_and_bounds() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    assert_eq!(grid.keys().collect::<Vec<_>>(), [48, 60, 72]);
    for (low, high, step) in [
        (48, 71, 12),
        (20, 20, 1),
        (72, 48, 1),
        (0, 127, 0),
        (0, 128, 1),
    ] {
        assert!(CalibrationGrid::new(low, high, step).is_err());
    }
    assert_eq!(CalibrationGrid::new(0, 127, 1).unwrap().keys().count(), 128);
    for (low, high) in [
        (0.1, 0.5),
        (-0.5, -0.1),
        (0., 0.),
        (-1.01, 1.),
        (-1., 1.01),
        (f32::NAN, 1.),
        (-1., f32::INFINITY),
    ] {
        assert!(OutputBounds::new(low, high).is_err());
    }
    for (low, high) in [(0., 1.), (-1., 0.), (-1., 1.)] {
        let bounds = OutputBounds::new(low, high).unwrap();
        assert!(CalibrationSettings::new(grid, bounds, 2., 1).is_ok());
        for bad in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(CalibrationSettings::new(grid, bounds, bad, 1).is_err());
        }
        assert!(CalibrationSettings::new(grid, bounds, 2., 0).is_err());
    }
}

#[test]
fn table_interpolates_in_semitones_and_requires_distinct_legal_outputs() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let bounds = OutputBounds::new(-0.5, 0.5).unwrap();
    let table = CalibrationTable::from_outputs(grid, bounds, &[-0.30, -0.02, 0.20]).unwrap();
    assert_eq!(table.grid(), grid);
    for (key, value) in [(20., -0.30), (54., -0.16), (66., 0.09), (80., 0.2)] {
        assert!((table.output_at(MusicalPitch::new(key).unwrap()).get() - value).abs() < 1e-6);
    }
    assert!(MusicalPitch::new(f64::NAN).is_err());
    for invalid in [
        &[0., 0., 0.1][..],
        &[0., 0.1][..],
        &[-0.6, 0., 0.1][..],
        &[0., f32::NAN, 0.1][..],
    ] {
        assert!(CalibrationTable::from_outputs(grid, bounds, invalid).is_err());
    }
}

#[test]
fn accurate_seed_finishes_in_one_sweep_and_wrong_scale_in_two() {
    for (zero, slope, passes) in [(60., 48., 1), (65., 36., 2)] {
        let mut engine = started(48, 72, 12, 2., 8, zero, slope);
        drive(&mut engine, |t| {
            measured(60. + 48. * f64::from(t.output.get()))
        });
        let report = engine.report().unwrap();
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.trials.len(), 3 * passes);
        for sweep in report.trials.chunks(3) {
            assert_eq!(
                sweep.iter().map(|p| p.trial.key).collect::<Vec<_>>(),
                [48, 60, 72]
            );
        }
        let table = engine.active_table().unwrap();
        for (out, expected) in table.outputs().iter().zip([-0.25, 0., 0.25]) {
            assert!((out.get() - expected).abs() < 1e-6);
        }
        assert_eq!(engine.output().get(), 0.);
    }
}

#[test]
fn robust_first_sweep_recovers_after_one_outlier() {
    let mut engine = started(48, 72, 4, 2., 3, 65., 36.);
    drive(&mut engine, |t| {
        let bad = if t.pass == 1 && t.key == 60 { 17. } else { 0. };
        measured(60. + 48. * f64::from(t.output.get()) + bad)
    });
    let report = engine.report().unwrap();
    assert_eq!(report.outcome, RunOutcome::Succeeded);
    assert_eq!(report.trials.len(), 14);
}

#[test]
fn unsupported_signed_response_has_one_bounded_retry() {
    for slope in [0., -48.] {
        let mut engine = started(48, 72, 4, 2., 8, 59., 80.);
        drive(&mut engine, |t| {
            measured(60. + slope * f64::from(t.output.get()))
        });
        let report = engine.report().unwrap();
        assert_eq!(
            report.outcome,
            RunOutcome::Failed(CalibrationFailure::UnsupportedResponse)
        );
        assert_eq!(report.trials.len(), 14);
        assert_ne!(report.trials[0].trial.output, report.trials[7].trial.output);
        assert_eq!(engine.output().get(), 0.);
    }
}

#[test]
fn compressed_or_far_outside_nominal_seed_stays_distinct_and_converges() {
    for (zero, slope) in [(-300., 6.), (60., 1e18)] {
        let mut engine = started(48, 72, 2, 2., 8, zero, slope);
        drive(&mut engine, |t| {
            measured(60. + 48. * f64::from(t.output.get()))
        });
        let report = engine.report().unwrap();
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        for sweep in report.trials.chunks(13) {
            assert_eq!(sweep.len(), 13);
            assert!(
                sweep
                    .windows(2)
                    .all(|p| p[0].trial.output < p[1].trial.output)
            );
            assert!(sweep.iter().all(|p| p.trial.output.get().abs() <= 0.5));
        }
    }
}

#[test]
fn curved_tracking_noise_and_slow_drift_converge_at_every_grid_point() {
    let mut engine = started(48, 72, 4, 2., 8, 64., 32.);
    drive(&mut engine, |t| {
        let u = f64::from(t.output.get());
        let noise = 0.0015 * f64::from(t.key + t.pass as u8).sin();
        measured(60. + 48. * u + 8. * u * u + noise + 0.001 * f64::from(t.pass))
    });
    let report = engine.report().unwrap();
    assert_eq!(report.outcome, RunOutcome::Succeeded, "{report:?}");
    assert!(report.trials.len() > 14);
    for (key, out) in engine
        .active_table()
        .unwrap()
        .grid()
        .keys()
        .zip(engine.active_table().unwrap().outputs())
    {
        let u = f64::from(out.get());
        assert!((60. + 48. * u + 8. * u * u - f64::from(key)).abs() * 100. <= 2.);
    }
}

#[test]
fn recalibration_uses_overlap_and_preserves_curvature_in_global_correction() {
    let mut engine = started(48, 72, 6, 0.2, 8, 60., 48.);
    let before = |u: f64| 60. + 48. * u + 20. * u * u;
    drive(&mut engine, |t| measured(before(t.output.get().into())));
    let old = engine.active_table().unwrap().clone();
    let config = settings(48, 78, 6, 0.2, 8);
    engine
        .start(config, scale(60., 48.), CalibrationMode::Recalibrate)
        .unwrap();
    drive(&mut engine, |t| {
        measured(before(t.output.get().into()) + 1.2)
    });
    let report = engine.report().unwrap();
    assert_eq!(report.outcome, RunOutcome::Succeeded, "{report:?}");
    assert_eq!(
        report.trials[..5]
            .iter()
            .map(|r| r.trial.output)
            .collect::<Vec<_>>(),
        old.outputs()
    );
    assert!(report.trials[5].trial.output > old.outputs()[4]);
    let first = &report.trials[..6];
    let second = &report.trials[6..12];
    let ratio = |s: &[PointResult]| {
        (s[2].trial.output.get() - s[1].trial.output.get())
            / (s[1].trial.output.get() - s[0].trial.output.get())
    };
    assert!((ratio(first) - 1.).abs() > 0.01);
    assert!((ratio(first) - ratio(second)).abs() < 1e-4);
}

#[test]
fn last_permitted_sweep_requires_all_fresh_extremes_in_tolerance() {
    let mut engine = started(48, 72, 12, 2., 1, 65., 36.);
    drive(&mut engine, |t| {
        measured(60. + 48. * f64::from(t.output.get()))
    });
    assert_eq!(
        engine.report().unwrap().outcome,
        RunOutcome::Failed(CalibrationFailure::PassLimit)
    );
    assert_eq!(engine.report().unwrap().trials.len(), 3);
    assert!(engine.active_table().is_none());
    for (low, high, tolerance, should_pass) in [
        (-1., 2.5, 2., false),
        (-4., 4., 2., false),
        (-4., 4., 6., true),
        (-2., 2., 2., true),
    ] {
        let mut engine = started(48, 72, 12, tolerance, 1, 60., 48.);
        drive(&mut engine, |t| Ok(band(f64::from(t.key), low, high)));
        let report = engine.report().unwrap();
        assert_eq!(report.outcome == RunOutcome::Succeeded, should_pass);
        assert_eq!(report.trials[0].in_tolerance, should_pass);
        if high - low > 2. * tolerance {
            assert!(matches!(
                report.outcome,
                RunOutcome::Failed(CalibrationFailure::Measurement(
                    AcquisitionFailure::Unstable(_)
                ))
            ));
        }
    }
}

#[test]
fn only_measurements_at_the_limiting_output_establish_unreachability() {
    let mut engine = started(48, 72, 12, 2., 8, 60., 48.);
    drive(&mut engine, |t| {
        measured(59. + 24. * f64::from(t.output.get()))
    });
    let report = engine.report().unwrap();
    assert_eq!(
        report.outcome,
        RunOutcome::Failed(CalibrationFailure::Unreachable {
            key: 72,
            limit: DigitalOutput(0.5)
        })
    );
    let evidence: Vec<_> = report
        .trials
        .iter()
        .filter(|p| p.trial.key == 72 && p.trial.output.get() == 0.5)
        .collect();
    assert!(evidence.len() >= 2);
    assert!(
        evidence
            .iter()
            .all(|p| (p.centre_error.unwrap().get() + 100.).abs() < 1e-6)
    );
    assert!(engine.active_table().is_none());
    let mut reachable = started(48, 72, 12, 2., 8, 60., 100.);
    drive(&mut reachable, |t| {
        let u = f64::from(t.output.get());
        measured(60. + 20. * u + 48. * u.powi(3))
    });
    let report = reachable.report().unwrap();
    assert_eq!(report.outcome, RunOutcome::Succeeded, "{report:?}");
    assert!(
        report
            .trials
            .iter()
            .any(|p| p.trial.output.get().abs() == 0.5)
    );
}

#[test]
fn limits_of_sample_precision_report_no_progress() {
    let mut engine = started(48, 72, 12, 1e-7, 12, 60., 48.);
    drive(&mut engine, |t| {
        measured(60.000_000_1 + 48. * f64::from(t.output.get()))
    });
    let report = engine.report().unwrap();
    assert_eq!(
        report.outcome,
        RunOutcome::Failed(CalibrationFailure::NoProgress),
        "{report:?}"
    );
    let bounds = OutputBounds::new(0., f32::from_bits(1)).unwrap();
    let settings =
        CalibrationSettings::new(CalibrationGrid::new(48, 72, 12).unwrap(), bounds, 2., 8).unwrap();
    engine
        .start(settings, scale(60., 48.), CalibrationMode::Calibrate)
        .unwrap();
    assert_eq!(
        engine.report().unwrap().outcome,
        RunOutcome::Failed(CalibrationFailure::NoProgress)
    );
    assert!(engine.action().is_none());
    assert_eq!(engine.output().get(), 0.);
}

#[test]
fn loss_and_instability_preserve_partial_report_and_clear_prior_map() {
    let bad = band(60., -5., 5.);
    for reason in [
        AcquisitionFailure::Timeout,
        AcquisitionFailure::Signal(PitchIssue::NoSignal),
        AcquisitionFailure::Signal(PitchIssue::Clipped),
        AcquisitionFailure::Unstable(bad),
    ] {
        let mut engine = started(48, 72, 12, 2., 1, 60., 48.);
        drive(&mut engine, |t| measured(f64::from(t.key)));
        assert!(engine.active_table().is_some());
        engine
            .start(
                settings(48, 72, 12, 2., 8),
                scale(60., 48.),
                CalibrationMode::Recalibrate,
            )
            .unwrap();
        drive(&mut engine, |t| {
            if t.key == 60 {
                Err(reason)
            } else {
                measured(f64::from(t.key))
            }
        });
        let report = engine.report().unwrap();
        assert_eq!(
            report.outcome,
            RunOutcome::Failed(CalibrationFailure::Measurement(reason))
        );
        assert_eq!(report.trials.len(), 2);
        assert!(report.trials[0].in_tolerance);
        assert_eq!(report.trials[1].evidence, Err(reason));
        assert!(engine.active_table().is_none());
        assert_eq!(engine.output().get(), 0.);
    }
}

#[test]
fn missing_or_ambiguous_pitch_cannot_verify_a_point() {
    let reason = AcquisitionFailure::Signal(PitchIssue::Ambiguous);
    for recovers in [true, false] {
        let mut engine = started(48, 72, 4, 2., 8, 64., 36.);
        drive(&mut engine, |t| {
            if t.key == 60 && (t.pass == 1 || !recovers) {
                Err(reason)
            } else {
                measured(60. + 48. * f64::from(t.output.get()))
            }
        });
        let report = engine.report().unwrap();
        if recovers {
            assert_eq!(report.outcome, RunOutcome::Succeeded);
            assert!(
                report.trials[report.trials.len() - 7..]
                    .iter()
                    .all(|p| p.in_tolerance)
            );
        } else {
            assert_eq!(
                report.outcome,
                RunOutcome::Failed(CalibrationFailure::Measurement(reason))
            );
            assert!(engine.active_table().is_none());
        }
    }
    let mut invalid = started(48, 72, 12, 2., 1, 60., 48.);
    drive(&mut invalid, |t| {
        let mut m = band(f64::from(t.key), 0., 0.);
        m.end_frame = m.first_frame;
        Ok(m)
    });
    assert_eq!(
        invalid.report().unwrap().outcome,
        RunOutcome::Failed(CalibrationFailure::Measurement(
            AcquisitionFailure::InvalidInterval
        ))
    );
}

#[test]
fn cancelled_interrupted_and_superseded_trials_cannot_change_the_active_map() {
    for interrupt in [false, true] {
        let mut engine = started(48, 72, 12, 2., 1, 60., 48.);
        drive(&mut engine, |t| measured(f64::from(t.key)));
        engine.interrupt();
        assert!(engine.active_table().is_some());
        engine
            .start(
                settings(48, 72, 12, 2., 8),
                scale(60., 48.),
                CalibrationMode::Recalibrate,
            )
            .unwrap();
        let stale = engine.action().unwrap();
        if interrupt {
            engine.interrupt();
        } else {
            engine.cancel();
        }
        let why = if interrupt {
            CalibrationFailure::Interrupted
        } else {
            CalibrationFailure::Cancelled
        };
        assert_eq!(engine.report().unwrap().outcome, RunOutcome::Failed(why));
        engine.observe(stale.id, measured(48.));
        assert!(engine.report().unwrap().trials.is_empty());
        assert_eq!(engine.output().get(), 0.);
        assert!(engine.active_table().is_none());
        engine
            .start(
                settings(48, 72, 12, 2., 1),
                scale(60., 48.),
                CalibrationMode::Calibrate,
            )
            .unwrap();
        let new = engine.action().unwrap();
        engine.observe(stale.id, measured(48.));
        assert_eq!(engine.action().unwrap(), new);
        engine.observe(new.id, measured(48.));
        let next = engine.action().unwrap();
        assert_eq!(next.key, 60);
        engine.observe(new.id, measured(48.));
        assert_eq!(engine.action().unwrap(), next);
        drive(&mut engine, |t| measured(f64::from(t.key)));
        assert_eq!(engine.report().unwrap().trials.len(), 3);
        assert_eq!(engine.report().unwrap().outcome, RunOutcome::Succeeded);
        assert_eq!(engine.output().get(), 0.);
    }
}
#[test]
fn recalibrate_can_start_with_a_previously_validated_table() {
    let config = settings(48, 72, 12, 2., 2);
    let table =
        CalibrationTable::from_outputs(config.grid(), config.bounds(), &[-0.25, 0., 0.25]).unwrap();
    let mut engine = Calibration::from_table(table);
    assert_eq!(engine.output().get(), 0.);
    engine
        .start(config, scale(70., 10.), CalibrationMode::Recalibrate)
        .unwrap();
    drive(&mut engine, |t| {
        measured(60. + 48. * f64::from(t.output.get()))
    });
    assert_eq!(engine.report().unwrap().outcome, RunOutcome::Succeeded);
    assert_eq!(engine.report().unwrap().trials.len(), 3);
    let mut blank = Calibration::default();
    assert_eq!(
        blank.start(config, scale(60., 48.), CalibrationMode::Recalibrate),
        Err(CalibrationConfigError::NoActiveCalibration)
    );
    for (zero, slope) in [(f64::NAN, 48.), (60., f64::INFINITY), (60., 0.), (60., -1.)] {
        assert!(NominalScale::new(zero, slope).is_err());
    }
}

#[test]
fn reachable_grids_converge_on_one_sided_and_asymmetric_routes() {
    let mut count = 0;
    let mut worst_pass = 0;
    let mut worst_error = 0_f64;
    for (lo, hi) in [(0., 0.75), (-0.75, 0.), (-0.22, 0.61)] {
        let width = f64::from(hi - lo);
        let middle = 0.5 * f64::from(lo + hi);
        let bounds = OutputBounds::new(lo, hi).unwrap();
        for curve in [-0.3, 0., 0.3] {
            for (zero, slope) in [(40., 37.), (90., 149.)] {
                for (bottom, top, step) in [(36, 84, 1), (36, 84, 12), (48, 72, 24), (36, 81, 5)] {
                    let forward = |u: f32| {
                        let x = (f64::from(u) - middle) / width;
                        60. + 84. * (x + curve * x * x)
                    };
                    let grid = CalibrationGrid::new(bottom, top, step).unwrap();
                    let config = CalibrationSettings::new(grid, bounds, 2., 8).unwrap();
                    let mut engine = Calibration::default();
                    engine
                        .start(config, scale(zero, slope), CalibrationMode::Calibrate)
                        .unwrap();
                    drive(&mut engine, |t| measured(forward(t.output.get())));
                    let report = engine.report().unwrap();
                    assert_eq!(
                        report.outcome,
                        RunOutcome::Succeeded,
                        "bounds {lo}..{hi}, curve {curve}, scale ({zero}, {slope}), grid {grid:?}, passes {}",
                        report.trials.last().unwrap().trial.pass
                    );
                    worst_pass = worst_pass.max(report.trials.last().unwrap().trial.pass);
                    for (key, out) in grid.keys().zip(engine.active_table().unwrap().outputs()) {
                        assert!((lo..=hi).contains(&out.get()));
                        let error = (forward(out.get()) - f64::from(key)).abs() * 100.;
                        assert!(error <= 2.);
                        worst_error = worst_error.max(error);
                    }
                    count += 1;
                }
            }
        }
    }
    eprintln!(
        "route matrix: {count} calibrations, most passes {worst_pass}, worst verified error {worst_error:.6} cents"
    );
}
#[test]
fn a_recreated_controller_rejects_capture_ids_from_the_replaced_instance() {
    let mut old = started(48, 72, 12, 2., 1, 60., 48.);
    drive(&mut old, |t| {
        measured(60. + 48. * f64::from(t.output.get()))
    });
    let stale = old.report().unwrap().trials.clone();
    let mut replacement = Calibration::from_table(old.active_table().unwrap().clone());
    replacement
        .start(
            settings(48, 72, 12, 2., 3),
            scale(60., 24.),
            CalibrationMode::Calibrate,
        )
        .unwrap();
    let first = replacement.action().unwrap();
    assert_eq!(first.output.get(), -0.5);
    for p in stale {
        replacement.observe(p.trial.id, p.evidence);
    }
    assert_eq!(replacement.action(), Some(first));
    assert!(replacement.active_table().is_none());
    assert!(replacement.report().unwrap().trials.is_empty());
}

#[test]
fn a_single_bad_reading_cannot_pin_a_later_correction_to_an_old_bracket() {
    for (curvature, pass, key, miss) in [(0., 2, 60, 2.), (8., 1, 68, 12.)] {
        let mut engine = started(48, 72, 4, 2., 8, 65., 36.);
        drive(&mut engine, |t| {
            let u = f64::from(t.output.get());
            let outlier = if t.pass == pass && t.key == key {
                miss
            } else {
                0.
            };
            measured(60. + 48. * u + curvature * u * u + outlier)
        });
        let report = engine.report().unwrap();
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "curvature {curvature}, {pass}/{key}"
        );
        for (key, out) in report
            .settings
            .grid()
            .keys()
            .zip(engine.active_table().unwrap().outputs())
        {
            let u = f64::from(out.get());
            assert!((60. + 48. * u + curvature * u * u - f64::from(key)).abs() * 100. <= 2.);
        }
    }
}

#[test]
fn a_point_accepted_at_the_tolerance_boundary_cannot_be_unreachable() {
    for direction in [-1., 1.] {
        let mut engine = started(37, 61, 12, 2., 8, 49., 24.);
        drive(&mut engine, |t| {
            let u = f64::from(t.output.get());
            measured(49. + 24. * u + direction * (0.25 - u * u - 0.02))
        });
        let report = engine.report().unwrap();
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "{:?}",
            report.outcome
        );
    }
}

#[test]
fn repeated_one_sided_wander_at_either_limit_explains_failure() {
    for side in [-1_f32, 1.] {
        let mut engine = started(48, 72, 12, 2., 8, 60., 24.);
        drive(&mut engine, |t| {
            let u = f64::from(t.output.get());
            let offset = -0.014 * f64::from(side);
            Ok(band(60. + 24. * u + offset, -1., 1.))
        });
        let key = if side > 0. { 72 } else { 48 };
        assert_eq!(
            engine.report().unwrap().outcome,
            RunOutcome::Failed(CalibrationFailure::Unreachable {
                key,
                limit: DigitalOutput(0.5 * side)
            })
        );
    }
}
#[test]
fn looking_up_a_measured_key_replays_the_exact_digital_sample() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let table = CalibrationTable::from_outputs(
        grid,
        OutputBounds::new(-1., 0.).unwrap(),
        &[-0.5, -0.25, -1e-20],
    )
    .unwrap();
    for (key, out) in grid.keys().zip(table.outputs()) {
        assert_eq!(
            table
                .output_at(MusicalPitch::new(f64::from(key)).unwrap())
                .get()
                .to_bits(),
            out.get().to_bits()
        );
    }
    assert_eq!(
        table.output_at(MusicalPitch::new(80.).unwrap()),
        table.outputs()[2]
    );
}
