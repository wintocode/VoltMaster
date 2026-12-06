mod support;
use support::{Wave, noise, tone};

#[test]
fn fixture_labels_and_octave_controls() {
    for (wave, period) in [
        (Wave::Sine, 192),
        (Wave::MissingFirst, 192),
        (Wave::EvenOnly, 96),
    ] {
        let x = tone(wave, 48_000, 250., 0.05, 0.31);
        assert_eq!(x.len(), 2400);
        let difference = |lag| {
            x.iter()
                .zip(&x[lag..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max)
        };
        assert!(difference(period) < 1e-5);
        assert!(difference(period / 2) > 0.1);
        let peak = x.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!((peak - 0.6).abs() < 1e-5);
    }
    assert_eq!(noise(241, 13), noise(241, 13));
    assert_ne!(noise(241, 13), noise(241, 14));
}

use voltmaster_core::{PitchDetector, PitchIssue};

fn cents(found: f64, reference: f64) -> f64 {
    1200. * (found / reference).log2()
}

#[test]
fn fundamental_and_true_upper_octave() {
    let mut detector = PitchDetector::new(48_000).unwrap();
    let hz = 436.7084;
    for (wave, truth) in [
        (Wave::WeakFirst, hz),
        (Wave::MissingFirst, hz),
        (Wave::EvenOnly, 2. * hz),
    ] {
        let data = tone(wave, 48_000, hz, 0.19, 1.84);
        let observed = detector.observe(&data).unwrap();
        assert!(
            cents(observed.frequency.get(), truth).abs() <= 1.,
            "{wave:?} {observed:?}"
        );
        assert!((0.0..=1.0).contains(&observed.periodicity));
        for intended in [hz / 2., hz * 2.] {
            let again = detector.observe(&data).unwrap();
            assert_eq!(again, observed, "target {intended} must have no influence");
        }
    }
}

#[test]
fn bright_waveforms_are_refined_beyond_the_first_period() {
    let mut detector = PitchDetector::new(48_000).unwrap();
    for (hz, wave) in [
        (2111.93, Wave::Saw),
        (2081.13, Wave::Square),
        (2096.17, Wave::Pulse),
        (349.16, Wave::Triangle),
        (12_497.25, Wave::Sine),
    ] {
        let x = tone(wave, 48_000, hz, 0.17, 0.62);
        let reading = detector.observe(&x).unwrap();
        assert!(
            cents(reading.frequency.get(), hz).abs() < 1.,
            "{wave:?} {hz} {reading:?}"
        );
    }
}

#[test]
fn rejects_bad_input_with_reasons() {
    assert!(matches!(
        PitchDetector::new(0),
        Err(PitchIssue::InvalidSampleRate)
    ));
    let mut detector = PitchDetector::new(48_000).unwrap();
    assert_eq!(detector.observe(&[]), Err(PitchIssue::TooShort));
    for level in [0., 0.37] {
        assert_eq!(
            detector.observe(&vec![level; 8192]),
            Err(PitchIssue::NoSignal)
        );
    }
    for bad in [f32::NAN, f32::INFINITY] {
        let mut x = tone(Wave::Sine, 48_000, 317., 0.15, 0.3);
        x[334] = bad;
        assert_eq!(detector.observe(&x), Err(PitchIssue::NonFinite));
    }
    let mut clipped = tone(Wave::Sine, 48_000, 344., 0.2, 0.42);
    for s in &mut clipped {
        *s = (*s * 3.).clamp(-1., 1.);
    }
    assert_eq!(detector.observe(&clipped), Err(PitchIssue::Clipped));
    assert_eq!(
        detector.observe(&noise(8192, 173)),
        Err(PitchIssue::Aperiodic)
    );
    let mut two = tone(Wave::Sine, 48_000, 440., 0.20, 1.);
    let other = tone(Wave::Sine, 48_000, 440. * 2_f64.sqrt(), 0.20, 0.2);
    for (a, b) in two.iter_mut().zip(other) {
        *a = 0.5 * (*a + b);
    }
    assert_eq!(detector.observe(&two), Err(PitchIssue::Ambiguous));
}

#[test]
fn faint_but_coherent_lower_octave_is_not_accepted_as_upper() {
    let mut d = PitchDetector::new(48_000).unwrap();
    let mut x = tone(Wave::Sine, 48_000, 701.4, 0.2, 1.2);
    let lower = tone(Wave::Sine, 48_000, 350.7, 0.2, 0.6);
    for (s, l) in x.iter_mut().zip(lower) {
        *s += 0.02 * l;
    }
    match d.observe(&x) {
        Ok(v) => assert!(cents(v.frequency.get(), 350.7).abs() < 1.0),
        Err(e) => assert_eq!(e, PitchIssue::Ambiguous),
    }
}

#[path = "support/matrix.rs"]
mod matrix;
#[test]
#[ignore = "held-out release measurement across three sample rates"]
fn full_matrix() {
    matrix::run();
}

#[test]
fn low_pulse_gets_more_audio_after_an_aperiodic_first_frame() {
    use voltmaster_core::{Acquisition, AcquisitionStatus};
    let rate = 44_100;
    let data = tone(
        Wave::Pulse,
        rate,
        9.100327951071314,
        21.,
        f64::from(4095651614u32 >> 16) / 65536. * std::f64::consts::TAU,
    );
    let mut a = Acquisition::new(rate).unwrap();
    a.begin(0, 0, data.len() as u64, 2.).unwrap();
    let status = a.push(0, &data);
    let AcquisitionStatus::Measured(m) = status else {
        panic!("{status:?}")
    };
    assert_eq!(
        m.first_frame, 0,
        "retain the contiguous prefix while extending the window"
    );
    assert!(cents(m.centre.get(), 9.100327951071314).abs() < 1.);
}

#[test]
fn high_weak_fundamental_has_evidence_at_an_integer_multiple_of_its_period() {
    let mut d = PitchDetector::new(44_100).unwrap();
    let x = tone(
        Wave::WeakFirst,
        44100,
        5960.047360551784,
        0.1,
        3.206786837074933,
    );
    let m = d.observe(&x).unwrap();
    assert!(cents(m.frequency.get(), 5960.047360551784).abs() < 1.);
}

#[test]
fn held_out_unpitched_controls_and_upper_band_limit() {
    for rate in [44_100, 48_000, 96_000] {
        let mut d = PitchDetector::new(rate).unwrap();
        for seed in [1813, 9001, 46827, 78603] {
            assert_eq!(
                d.observe(&noise(rate as usize / 5, seed)),
                Err(PitchIssue::Aperiodic)
            );
        }
        let n = rate as usize / 5;
        assert_eq!(d.observe(&vec![0.; n]), Err(PitchIssue::NoSignal));
        assert_eq!(d.observe(&vec![0.25; n]), Err(PitchIssue::NoSignal));
        let mut clipped = tone(Wave::Sine, rate, 534.28, 0.2, 2.);
        for s in &mut clipped {
            *s = (*s * 4.).clamp(-1., 1.);
        }
        assert_eq!(d.observe(&clipped), Err(PitchIssue::Clipped));
        let pure = tone(Wave::Sine, rate, 14_927., 0.2, 1.57);
        assert!(matches!(
            d.observe(&pure),
            Err(PitchIssue::OutOfRange | PitchIssue::Aperiodic | PitchIssue::Ambiguous)
        ));
        let mut x = tone(Wave::Sine, rate, 524.95, 0.2, 0.75);
        let y = tone(Wave::Sine, rate, 745.14, 0.2, 1.95);
        for (a, b) in x.iter_mut().zip(y) {
            *a = (*a + b) * 0.4;
        }
        assert_eq!(d.observe(&x), Err(PitchIssue::Ambiguous));
    }
}

#[test]
fn scope_of_validated_sample_rates_and_pitch_limits() {
    for rate in [8_000, 88_200, 192_000] {
        assert!(matches!(
            PitchDetector::new(rate),
            Err(PitchIssue::UnsupportedSampleRate)
        ));
    }
    for rate in [44_100, 48_000, 96_000] {
        let mut d = PitchDetector::new(rate).unwrap();
        for (hz, seconds) in [(4.025, 4.), (12_995., 0.1)] {
            let x = tone(Wave::Sine, rate, hz, seconds, 1.38);
            let found = d.observe(&x).unwrap();
            assert!(cents(found.frequency.get(), hz).abs() < 1.);
        }
        assert!(d.observe(&tone(Wave::Sine, rate, 3.87, 4., 1.38)).is_err());
    }
}

#[test]
fn weak_partials_reveal_a_longer_period_without_a_line_at_the_half_frequency() {
    let mut d = PitchDetector::new(48_000).unwrap();
    for (strong, weak) in [(2., 3.), (3., 1.)] {
        let x: Vec<_> = (0..9600)
            .map(|i| {
                let phase = std::f64::consts::TAU * 440. * i as f64 / 48_000.;
                (0.45 * ((strong * phase).sin() + 0.03 * (weak * phase + 0.11).sin())) as f32
            })
            .collect();
        match d.observe(&x) {
            Ok(m) => assert!(
                cents(m.frequency.get(), 440.).abs() < 1.,
                "{strong} {weak} {m:?}"
            ),
            Err(issue) => assert_eq!(issue, PitchIssue::Ambiguous),
        }
    }
}

#[test]
fn heavily_clipped_high_notes_and_a_below_rail_square() {
    let mut d = PitchDetector::new(48_000).unwrap();
    for (hz, phase) in [(8000., 0.), (12000., 0.15)] {
        let x: Vec<_> = (0..9600)
            .map(|i| {
                (2. * (std::f64::consts::TAU * hz * i as f64 / 48000. + phase).sin()).clamp(-1., 1.)
                    as f32
            })
            .collect();
        assert_eq!(d.observe(&x), Err(PitchIssue::Clipped));
    }
    let square: Vec<_> = (0..9600)
        .map(|i| if i % 192 < 96 { 0.5 } else { -0.5 })
        .collect();
    let m = d.observe(&square).unwrap();
    assert!(cents(m.frequency.get(), 250.).abs() < 1.);
}

#[test]
fn two_mistuned_partials_cannot_certify_a_missing_fundamental() {
    let mut d = PitchDetector::new(48_000).unwrap();
    let x: Vec<_> = (0..9600)
        .map(|i| {
            let phase = std::f64::consts::TAU * 221.97 * i as f64 / 48_000.;
            (0.45 * ((2. * phase).sin() + 0.78 * (3. * 2f64.powf(5. / 1200.) * phase + 0.11).sin()))
                as f32
        })
        .collect();
    assert_eq!(d.observe(&x), Err(PitchIssue::Ambiguous));
}
