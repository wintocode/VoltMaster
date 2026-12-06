use voltmaster_core::{calibration::CalibrationGrid, correction::*};
use voltmaster_link::musical::{AudioControl, HeldPoint, Profile, Settings};

#[test]
fn verified_profile_roundtrips_musical_units_and_rejects_partial_evidence() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let settings = Settings::new(grid, 2., 8).unwrap();
    let curve = CorrectionCurve::from_knots(
        grid,
        &[48.25, 60.75, 72.99].map(|v| CommandPitch::new(v).unwrap()),
        CommandRange::MIDI,
    )
    .unwrap();
    let points: Vec<_> = grid
        .keys()
        .zip(curve.knots())
        .map(|(key, q)| {
            let hz = 440. * 2f64.powf((f64::from(key) - 69.) / 12.);
            HeldPoint {
                key,
                command: q.get(),
                pass: 2,
                centre: hz,
                low: hz,
                high: hz,
            }
        })
        .collect();
    let profile = Profile::new(settings, curve, &points).unwrap();
    let encoded = profile.encode();
    assert_eq!(Profile::decode(&encoded).unwrap(), profile);
    assert!(Profile::decode(&encoded[..encoded.len() - 1]).is_err());
    assert!(Profile::decode(b"VMB1\x01").is_err());
    assert!(Profile::new(settings, profile.curve.clone(), &points[..2]).is_err());
    let audio = AudioControl::default();
    audio.publish(Some(&profile.curve));
    assert_eq!(audio.corrected_pitch(54.).unwrap(), 54.5);
    audio.publish(None);
    assert!(audio.corrected_pitch(54.).is_none());
}

#[test]
fn fractional_playback_continues_edges_before_clamping_to_command_limits() {
    let grid = CalibrationGrid::new(48, 72, 12).unwrap();
    let commands = [51., 63., 79.].map(|q| CommandPitch::new(q).unwrap());
    let curve =
        CorrectionCurve::from_knots(grid, &commands, CommandRange::new(50., 80.).unwrap()).unwrap();
    let audio = AudioControl::default();
    audio.publish(Some(&curve));
    for target in [0., 47.25, 47.5, 48., 54.25, 71.5, 72., 72.5, 72.9, 127.] {
        let expected = curve
            .command_for(voltmaster_core::calibration::MusicalPitch::new(target).unwrap())
            .get();
        assert!((audio.corrected_pitch(target).unwrap() - expected).abs() < 1e-10);
    }
}

#[test]
fn expressive_targets_beyond_midi_endpoints_use_remaining_command_headroom() {
    let audio = AudioControl::default();
    for (low, high, commands, target, expected) in [
        (0, 12, [12., 24.], -2., 10.),
        (60, 72, [48., 60.], 129., 117.),
    ] {
        let grid = CalibrationGrid::new(low, high, 12).unwrap();
        let commands = commands.map(|q| CommandPitch::new(q).unwrap());
        let curve = CorrectionCurve::from_knots(grid, &commands, CommandRange::MIDI).unwrap();
        audio.publish(Some(&curve));
        assert_eq!(audio.corrected_pitch(target), Some(expected));
    }
}
