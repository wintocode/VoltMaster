use voltmaster_core::PitchDetector;

#[test]
fn moving_pitch_phase_estimate_matches_the_full_window_midpoint() {
    let mut failures = Vec::new();
    for rate in [44_100, 48_000, 96_000] {
        for shape in ["sine", "saw", "triangle"] {
            for speed in [-2.0_f64, -1.8, 1.8, 2.] {
                let mut measured = 0;
                for centre_note in [36., 48., 50., 51., 52., 60., 72., 84.] {
                    let seconds_per_window = if centre_note <= 51. { 0.5 } else { 0.125 };
                    let len = (f64::from(rate) * seconds_per_window) as usize;
                    let mut phase = 0.123f64;
                    let samples: Vec<f32> = (0..len)
                        .map(|i| {
                            let seconds =
                                (i as f64 + 0.5) / f64::from(rate) - seconds_per_window / 2.;
                            let note = centre_note + speed * seconds;
                            let hz = 440. * 2f64.powf((note - 69.) / 12.);
                            phase = (phase + hz / f64::from(rate)).fract();
                            (0.3 * match shape {
                                "sine" => (std::f64::consts::TAU * phase).sin(),
                                "saw" => {
                                    (1..=16)
                                        .map(|k| {
                                            (std::f64::consts::TAU * phase * f64::from(k)).sin()
                                                / f64::from(k)
                                        })
                                        .sum::<f64>()
                                        * 0.5
                                }
                                _ => 1. - 4. * (phase - 0.5).abs(),
                            }) as f32
                        })
                        .collect();
                    match PitchDetector::new(rate).unwrap().observe(&samples) {
                        Ok(observation) => {
                            measured += 1;
                            let expected = 440. * 2f64.powf((centre_note - 69.) / 12.);
                            let cents = 1200. * (observation.frequency.get() / expected).log2();
                            if cents.abs() > 1. {
                                failures.push(format!(
                                    "{rate} {shape} MIDI{centre_note}: {cents:+.3} cents"
                                ));
                            }
                        }
                        Err(issue) => assert!(
                            speed.abs() == 2.,
                            "{rate} {shape} MIDI{centre_note} at {speed} st/sec: {issue:?}"
                        ),
                    }
                }
                assert!(measured > 0, "no accepted {shape} ramp frames at {rate}");
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
