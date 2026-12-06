use std::f64::consts::TAU;
use voltmaster_core::{Acquisition, AcquisitionFailure, AcquisitionStatus, PitchIssue};

const RATE: u32 = 48_000;
fn signal(frames: usize, frequency: impl Fn(usize) -> f64) -> Vec<f32> {
    let mut phase = 0.37_f64;
    (0..frames)
        .map(|i| {
            let s = (0.45 * phase.sin()) as f32;
            phase = (phase + TAU * frequency(i) / f64::from(RATE)) % TAU;
            s
        })
        .collect()
}
fn feed(a: &mut Acquisition, start: u64, x: &[f32], chunks: &[usize]) -> AcquisitionStatus {
    let mut index = 0;
    let mut status = AcquisitionStatus::Pending;
    for &size in chunks.iter().cycle() {
        if index == x.len() {
            break;
        }
        let end = (index + size).min(x.len());
        status = a.push(start + index as u64, &x[index..end]);
        index = end;
    }
    status
}
fn measured(status: AcquisitionStatus) -> voltmaster_core::Measurement {
    match status {
        AcquisitionStatus::Measured(m) => m,
        other => panic!("expected pitch, got {other:?}"),
    }
}
fn cents(f: f64, reference: f64) -> f64 {
    1200. * (f / reference).log2()
}

#[test]
fn old_and_settling_audio_are_discarded_across_host_blocks() {
    let x = signal(60_000, |i| {
        if i < 2400 {
            220.
        } else if i < 4800 {
            220. + 220. * (i - 2400) as f64 / 2400.
        } else {
            440.
        }
    });
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(100, 4800, 60_100, 2.).unwrap();
    let small = measured(feed(&mut a, 100, &x, &[1, 128, 509, 37]));
    a.begin(100, 4800, 60_100, 2.).unwrap();
    assert_eq!(measured(a.push(100, &x)), small);
    assert!(small.first_frame >= 4900 && small.end_frame <= 60_100);
    assert!(small.observations >= 3);
    assert!(cents(small.centre.get(), 440.).abs() < 1.);
}

#[test]
fn new_command_or_input_gap_cannot_reuse_old_windows() {
    let old = signal(24_000, |_| 220.);
    let new = signal(65_000, |_| 659.27);
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(0, 0, 100_000, 2.).unwrap();
    assert_eq!(a.push(0, &old), AcquisitionStatus::Pending);
    a.begin(24_000, 0, 100_000, 2.).unwrap();
    assert_eq!(a.push(24_000, &new[..18_000]), AcquisitionStatus::Pending);
    let result = measured(a.push(50_000, &new[..50_000]));
    assert!(result.first_frame >= 50_000);
    assert!(cents(result.centre.get(), 659.27).abs() < 1.);
    a.begin(0, 0, 28_000, 2.).unwrap();
    a.push(0, &new[..12_000]);
    assert_eq!(
        a.push(17_000, &new[..16_000]),
        AcquisitionStatus::Failed(AcquisitionFailure::Timeout)
    );
    assert_eq!(
        a.push(28_000, &[]),
        AcquisitionStatus::Failed(AcquisitionFailure::Timeout)
    );
}

#[test]
fn repeated_wander_depends_on_selected_tolerance() {
    let x = signal(96_000, |i| {
        440. * 2_f64.powf((if i / 4800 % 2 == 0 { -4. } else { 4. }) / 1200.)
    });
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(0, 0, 96_000, 2.).unwrap();
    let status = feed(&mut a, 0, &x, &[128]);
    let AcquisitionStatus::Failed(AcquisitionFailure::Unstable(report)) = status else {
        panic!("{status:?}")
    };
    assert!((7.5..8.5).contains(&report.spread_cents()));
    a.begin(0, 0, 96_000, 6.).unwrap();
    let report = measured(feed(&mut a, 0, &x, &[1000, 90]));
    assert!((7.5..8.5).contains(&report.spread_cents()));
}

#[test]
fn lost_input_and_deadline_remain_distinguishable() {
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(0, 0, 48_000, 2.).unwrap();
    assert_eq!(
        a.push(48_000, &[]),
        AcquisitionStatus::Failed(AcquisitionFailure::Timeout)
    );
    a.begin(0, 0, 48_000, 2.).unwrap();
    assert_eq!(
        a.push(0, &vec![0.; 48_000]),
        AcquisitionStatus::Failed(AcquisitionFailure::Signal(PitchIssue::NoSignal))
    );
    let mut x = signal(60_000, |_| 880.);
    x[4800..9600].fill(0.);
    a.begin(0, 0, 60_000, 2.).unwrap();
    let result = measured(feed(&mut a, 0, &x, &[383]));
    assert!(cents(result.centre.get(), 880.).abs() < 1.);
    assert!(a.begin(0, 0, 1000, f64::NAN).is_err());
    assert!(a.begin(u64::MAX, 1, u64::MAX, 2.).is_err());
}

#[test]
fn low_note_can_use_a_longer_window_without_a_target_hint() {
    let x = signal(288_000, |_| 25.37);
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(0, 0, 288_000, 2.).unwrap();
    let result = measured(feed(&mut a, 0, &x, &[997]));
    assert!(cents(result.centre.get(), 25.37).abs() < 1.);
}

#[test]
fn continuous_wander_cannot_repeat_at_the_analysis_window_rate_unseen() {
    for phase in [0.0, std::f64::consts::FRAC_PI_2] {
        let x = signal(60_000, |i| {
            let swing = 4. * (TAU * 10. * i as f64 / f64::from(RATE) + phase).sin();
            440. * 2_f64.powf(swing / 1200.)
        });
        let mut a = Acquisition::new(RATE).unwrap();
        a.begin(0, 0, x.len() as u64, 2.).unwrap();
        let status = feed(&mut a, 0, &x, &[57, 128, 311]);
        assert!(
            matches!(
                status,
                AcquisitionStatus::Failed(AcquisitionFailure::Unstable(_))
            ),
            "phase {phase} {status:?}"
        );
        a.begin(0, 0, x.len() as u64, 6.).unwrap();
        let report = measured(feed(&mut a, 0, &x, &[128]));
        assert!(report.spread_cents() > 4. && report.spread_cents() < 12.);
    }
}

#[test]
fn fast_wander_on_a_low_carrier_respects_tolerance() {
    for phase in [0., std::f64::consts::FRAC_PI_2] {
        let x = signal(144_000, |i| {
            let swing = 4. * (TAU * 10. * i as f64 / f64::from(RATE) + phase).sin();
            65.4 * 2_f64.powf(swing / 1200.)
        });
        let mut a = Acquisition::new(RATE).unwrap();
        a.begin(0, 0, x.len() as u64, 2.).unwrap();
        let st = feed(&mut a, 0, &x, &[128]);
        assert!(
            matches!(
                st,
                AcquisitionStatus::Failed(AcquisitionFailure::Unstable(_))
            ),
            "{st:?}"
        );
        a.begin(0, 0, x.len() as u64, 6.).unwrap();
        let m = measured(feed(&mut a, 0, &x, &[111, 533]));
        assert!(m.spread_cents() > 4. && m.spread_cents() < 12.);
    }
}

#[test]
fn alternating_dropouts_cannot_confirm_a_stable_return() {
    for noisy in [false, true] {
        let mut x = signal(96_000, |_| 440.);
        let mut seed = 77u32;
        for (i, v) in x.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if i / 4800 % 2 == 1 {
                *v = if noisy {
                    0.45 * (seed as f32 / u32::MAX as f32 - 0.5)
                } else {
                    0.
                };
            }
        }
        let mut a = Acquisition::new(RATE).unwrap();
        a.begin(0, 0, 96_000, 2.).unwrap();
        assert!(matches!(
            feed(&mut a, 0, &x, &[128]),
            AcquisitionStatus::Failed(_)
        ));
    }
}

#[test]
fn noisy_attack_gives_way_to_fresh_settled_audio() {
    for bad_frames in [4_800, 72_000] {
        let mut x = signal(bad_frames + 52_800, |_| 440.);
        let mut seed = 77u32;
        for v in &mut x[..bad_frames] {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = 0.45 * (seed as f32 / u32::MAX as f32 - 0.5);
        }
        let mut a = Acquisition::new(RATE).unwrap();
        a.begin(0, 0, x.len() as u64, 2.).unwrap();
        let m = measured(feed(&mut a, 0, &x, &[39, 256]));
        assert!(m.first_frame >= bad_frames as u64);
        assert!(cents(m.centre.get(), 440.).abs() < 1.);
    }
}

#[test]
fn wider_user_tolerance_allows_a_resolvable_nine_cent_wander() {
    let x = signal(96_000, |i| {
        let modulation = 9. * (TAU * 4. * i as f64 / f64::from(RATE) + 0.67).sin();
        440. * 2f64.powf(modulation / 1200.)
    });
    let mut a = Acquisition::new(RATE).unwrap();
    a.begin(0, 0, 96_000, 2.).unwrap();
    assert!(matches!(
        a.push(0, &x),
        AcquisitionStatus::Failed(AcquisitionFailure::Unstable(_))
    ));
    a.begin(0, 0, 96_000, 12.).unwrap();
    let m = measured(a.push(0, &x));
    assert!((13.0..24.).contains(&m.spread_cents()));
}

#[test]
fn identification_can_be_shorter_while_tuning_keeps_six_windows_across_buffer_sizes() {
    for frequency in [440., 65.4064] {
        let x = signal(160_000, |_| frequency);
        for chunks in [&[128][..], &[2048][..], &[1, 17, 512, 4096][..]] {
            let mut identification = Acquisition::for_identification(RATE).unwrap();
            identification.begin(0, 9600, 160_000, 20.).unwrap();
            let short = measured(feed(&mut identification, 0, &x, chunks));
            assert_eq!(short.observations, 2);
            let mut tuning = Acquisition::new(RATE).unwrap();
            tuning.begin(0, 9600, 160_000, 2.).unwrap();
            let full = measured(feed(&mut tuning, 0, &x, chunks));
            assert_eq!(full.observations, 6);
            assert_eq!(
                3 * (short.end_frame - short.first_frame),
                full.end_frame - full.first_frame
            );
            assert!(short.end_frame < full.end_frame);
            assert!(cents(short.centre.get(), frequency).abs() < 1.);
        }
    }
}
