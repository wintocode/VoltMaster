use voltmaster_core::{
    calibration::{CalibrationGrid, MusicalPitch},
    correction::CommandRange,
    discovery::*,
};

#[test]
fn acoustic_ramp_finds_a_sharp_vco_despite_an_unrelated_clock_and_return_delay() {
    let grid = CalibrationGrid::new(36, 99, 7).unwrap();
    let rate = 48000;
    let mut trace = SweepTrace::new(25., 100., rate, 25. * f64::from(rate)).unwrap();
    let base = 13_525_000;
    let delay = 2544;
    for i in 0..220 {
        let frame = base + i * 6000;
        let x = ((frame as f64 - (base + 48000 + delay) as f64) / (25. * 48000.)).clamp(0., 1.);
        let hz = 440. * 2f64.powf((25. + 75. * x + 7. - 69.) / 12.);
        trace.push(SweepObservation { middle: frame, hz });
    }
    let seed = trace.fit_seed(grid, CommandRange::MIDI).unwrap();
    assert!((seed.command_for(MusicalPitch::new(36.).unwrap()).get() - 29.).abs() < 0.25);
    assert_eq!(seed.knots().len(), 10);
    assert!((seed.knots()[9].get() - 92.).abs() < 0.25);
}

#[test]
fn flat_or_discontinuous_returns_do_not_seed_a_curve() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let mut trace = SweepTrace::new(48., 72., 48000, 480000.).unwrap();
    for i in 0..100 {
        trace.push(SweepObservation {
            middle: i * 6000,
            hz: 220.,
        });
    }
    assert!(trace.fit_seed(grid, CommandRange::MIDI).is_err());
    let mut broken = SweepTrace::new(48., 72., 48000, 480000.).unwrap();
    for i in 0..100 {
        if (24..60).contains(&i) {
            continue;
        }
        let p = 48. + 24. * ((i as f64 - 6.) / 80.).clamp(0., 1.);
        broken.push(SweepObservation {
            middle: i * 6000,
            hz: 440. * 2f64.powf((p - 69.) / 12.),
        });
    }
    assert!(broken.fit_seed(grid, CommandRange::MIDI).is_err());
}
