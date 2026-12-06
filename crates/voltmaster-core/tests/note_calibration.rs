use voltmaster_core::{
    Hertz, Measurement,
    calibration::{CalibrationGrid, RunOutcome},
    correction::{CommandPitch, CommandRange, CorrectionCurve},
    note_solver::NoteVerification,
};

fn read(p: f64, lo: f64, hi: f64) -> Measurement {
    let hz = |n: f64| Hertz::new(440. * 2f64.powf((n - 69.) / 12.)).unwrap();
    Measurement {
        centre: hz(p),
        low: hz(p + lo / 100.),
        high: hz(p + hi / 100.),
        observations: 6,
        first_frame: 100,
        end_frame: 49000,
    }
}
#[test]
fn all_ten_keys_are_verified_on_one_pass_of_a_curved_wrong_slope() {
    let grid = CalibrationGrid::new(36, 99, 7).unwrap();
    let commands: Vec<_> = grid
        .keys()
        .map(|k| CommandPitch::new(f64::from(k)).unwrap())
        .collect();
    let seed = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
    let plant = |q: f64| 60. + 0.954 * (q - 60.) + 0.6 + 0.00009 * (q - 62.).powi(2);
    let mut keys = Vec::new();
    while let Some(t) = run.next_trial() {
        keys.push(t.key);
        run.observe(t.id, Ok(read(plant(t.command.get()), -0.05, 0.05)));
    }
    assert_eq!(run.outcome(), RunOutcome::Succeeded);
    assert_eq!(&keys[keys.len() - 10..], grid.keys().collect::<Vec<_>>());
    let curve = run.verified_curve().unwrap();
    for (k, q) in grid.keys().zip(curve.knots()) {
        assert!((plant(q.get()) - f64::from(k)).abs() * 100. < 2.);
    }
}
#[test]
fn unstable_c2_never_activates_a_curve() {
    let grid = CalibrationGrid::new(36, 48, 12).unwrap();
    let seed = CorrectionCurve::from_knots(
        grid,
        &[
            CommandPitch::new(36.).unwrap(),
            CommandPitch::new(48.).unwrap(),
        ],
        CommandRange::MIDI,
    )
    .unwrap();
    let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
    let t = run.next_trial().unwrap();
    run.observe(t.id, Ok(read(36. - 0.0012, -1.33, 9.41)));
    assert!(matches!(run.outcome(), RunOutcome::Failed(_)));
    assert!(run.verified_curve().is_none());
}

#[test]
fn large_offsets_and_non_default_octave_scaling_converge() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let commands: Vec<_> = grid
        .keys()
        .map(|key| CommandPitch::new(f64::from(key)).unwrap())
        .collect();
    let seed = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    for slope in [0.957, 1. / 0.957] {
        for offset in [-17.5, 17.5] {
            let plant = |command: f64| 60. + slope * (command - 60.) + offset;
            let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
            while let Some(trial) = run.next_trial() {
                run.observe(trial.id, Ok(read(plant(trial.command.get()), -0.5, 0.5)));
            }
            assert_eq!(
                run.outcome(),
                RunOutcome::Succeeded,
                "slope {slope}, offset {offset}"
            );
            for (key, command) in grid.keys().zip(run.verified_curve().unwrap().knots()) {
                assert!((plant(command.get()) - f64::from(key)).abs() * 100. < 1.5);
            }
        }
    }
}

#[test]
fn octave_offset_with_common_drift_can_converge_without_relaxing_tolerance() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let commands: Vec<_> = grid
        .keys()
        .map(|key| CommandPitch::new(f64::from(key) - 11.291).unwrap())
        .collect();
    let seed = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
    while let Some(trial) = run.next_trial() {
        let drift = 0.015 * f64::from(trial.pass - 1);
        let pitch = trial.command.get() + 11.332 + drift;
        run.observe(trial.id, Ok(read(pitch, -0.35, 0.35)));
    }
    assert_eq!(run.outcome(), RunOutcome::Succeeded);
}

#[test]
fn incomplete_pass_recentres_passing_points_instead_of_pinning_them_during_drift() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let commands: Vec<_> = grid
        .keys()
        .map(|key| CommandPitch::new(f64::from(key)).unwrap())
        .collect();
    let seed = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
    let mut second = Vec::new();
    let mut recentered = false;
    while let Some(trial) = run.next_trial() {
        if trial.pass == 3 && trial.key == 48 {
            assert_eq!(trial.key, 48);
            let previous = second[0];
            assert!(
                trial.command.get() < previous - 0.005,
                "passing point stayed pinned at {previous} despite a moving common offset"
            );
            recentered = true;
        }
        if trial.pass == 2 {
            second.push(trial.command.get());
        }
        let q = trial.command.get();
        let curve = 0.04 * (1. - (q - 60.).abs() / 12.).max(0.);
        let drift = 0.0083 * f64::from(trial.pass - 1);
        run.observe(trial.id, Ok(read(q + 0.03 + curve + drift, -0.25, 0.25)));
    }
    assert!(recentered, "fixture must reach a third pass");
    assert_eq!(run.outcome(), RunOutcome::Succeeded);
}

#[test]
fn isolated_bad_sweep_estimate_is_corrected_before_a_curve_can_be_published() {
    let grid = CalibrationGrid::new(36, 84, 3).unwrap();
    let commands: Vec<_> = grid
        .keys()
        .map(|key| {
            let error = if key == 51 { -0.45 } else { 0. };
            CommandPitch::new(f64::from(key) - 12.22 + error).unwrap()
        })
        .collect();
    let seed = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    let mut run = NoteVerification::new(&seed, CommandRange::MIDI, 2., 8).unwrap();
    let mut bad_point_observed = false;
    let mut final_pass = Vec::new();
    while let Some(trial) = run.next_trial() {
        let pitch = trial.command.get() + 12.22;
        if trial.key == 51 && (pitch - 51.).abs() * 100. > 40. {
            bad_point_observed = true;
            assert!(run.verified_curve().is_none());
        }
        if trial.key == 36 {
            final_pass.clear();
        }
        final_pass.push((trial.key, pitch));
        run.observe(trial.id, Ok(read(pitch, -0.25, 0.25)));
    }
    assert!(bad_point_observed);
    assert_eq!(run.outcome(), RunOutcome::Succeeded);
    assert_eq!(final_pass.len(), 17);
    for (key, pitch) in final_pass {
        assert!((pitch - f64::from(key)).abs() * 100. <= 1.75);
    }
    let curve = run.verified_curve().unwrap();
    for (key, command) in grid.keys().zip(curve.knots()) {
        assert!((command.get() + 12.22 - f64::from(key)).abs() * 100. <= 1.75);
    }
}
