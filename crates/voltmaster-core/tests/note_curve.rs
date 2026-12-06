use voltmaster_core::{
    calibration::{CalibrationGrid, MusicalPitch},
    correction::{CommandPitch, CommandRange, CorrectionCurve},
};

#[test]
fn midpoint_uses_command_semitones() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let at = |v| MusicalPitch::new(v).unwrap();
    let commands = [47.25, 60., 72.5].map(|x| CommandPitch::new(x).unwrap());
    let curve = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
    assert_eq!(curve.command_for(at(54.)).get(), 53.625);
    assert_eq!(curve.command_for(at(47.)).get(), 46.1875);
    assert!((curve.command_for(at(100.)).get() - (72.5 + 28. * 12.5 / 12.)).abs() < 1e-10);
    assert!(CommandPitch::new(f64::NAN).is_err());
    assert!(CorrectionCurve::from_knots(grid, &commands[..2], CommandRange::MIDI).is_err());
    assert!(
        CorrectionCurve::from_knots(
            grid,
            &[commands[0], commands[0], commands[2]],
            CommandRange::MIDI
        )
        .is_err()
    );
    assert!(
        CorrectionCurve::from_knots(grid, &commands, CommandRange::new(50., 80.).unwrap()).is_err()
    );
}

#[test]
fn continuation_uses_each_edge_slope_and_respects_command_limits() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let commands = [51., 63., 79.].map(|q| CommandPitch::new(q).unwrap());
    let curve =
        CorrectionCurve::from_knots(grid, &commands, CommandRange::new(50., 80.).unwrap()).unwrap();
    let at = |p| curve.command_for(MusicalPitch::new(p).unwrap()).get();
    assert_eq!(at(47.5), 50.5);
    assert_eq!(at(48.), 51.);
    assert!((at(72.5) - (79. + 2. / 3.)).abs() < 1e-10);
    assert_eq!(at(0.), 50.);
    assert_eq!(at(127.), 80.);
}
