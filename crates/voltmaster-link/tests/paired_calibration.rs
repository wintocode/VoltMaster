use std::sync::atomic::Ordering::{Acquire, Release};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use voltmaster_core::calibration::CalibrationGrid;
use voltmaster_link::{
    Endpoint, Role,
    location::Position,
    musical::{Operation, Settings},
};

#[test]
fn real_sockets_sweep_a_return_verify_each_note_and_play_without_listener() {
    exercise_pair("detuned", |q| 60. + 0.96 * (q - 60.) + 1.25);
}
#[test]
fn extends_a_short_sweep_and_does_a_fresh_search_after_previous_success() {
    exercise_pair("extension", |q| 57. + 0.8 * (q - 57.));
}
fn exercise_pair(label: &str, plant: impl Fn(f64) -> f64) {
    let dir = PathBuf::from(format!("/tmp/vm-musical-{label}-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    let at = |index| Position {
        project: "fixture".into(),
        live_project: if label == "extension" {
            String::new()
        } else {
            "live".into()
        },
        branch: "track".into(),
        index: Some(index),
    };
    main.set_location(at(0), "source".into());
    listener.set_location(at(2), "return".into());
    main.set_mode(3);
    listener.set_mode(3);
    let grid = CalibrationGrid::new(57, 69, 6).unwrap();
    main.music()
        .set_settings(Settings::new(grid, 2., 5).unwrap());
    let rate = 48000u32;
    main.music().audio.rate.store(rate, Release);
    if label == "extension" {
        let deadline = Instant::now() + Duration::from_secs(3);
        while main.view().listeners.is_empty() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
        main.connect_listener(main.view().listeners[0].code);
    }
    main.run(Operation::Calibrate);
    let until = Instant::now() + Duration::from_secs(120);
    let mut frames = 0u64;
    let mut serial = 0;
    let mut start = 0;
    let mut phase = 0.;
    let mut started = false;
    let mut prior_status = String::new();
    let mut completed = 0;
    let mut second_discovery = false;
    while Instant::now() < until {
        let drive = main.music().audio.command().unwrap();
        if drive.serial != serial {
            serial = drive.serial;
            start = frames;
            main.music().audio.started.store(serial, Release);
        }
        let duration = (drive.seconds * f64::from(rate)).round() as u64;
        let mut block = [0f32; 960];
        for (i, s) in block.iter_mut().enumerate() {
            let elapsed = frames + i as u64 - start;
            let f = if duration == 0 {
                1.
            } else {
                (elapsed as f64 / duration as f64).min(1.)
            };
            let q = drive.from + f * (drive.to - drive.from);
            let p = plant(q);
            if drive.gate {
                phase = (phase
                    + std::f64::consts::TAU * 440. * 2f64.powf((p - 69.) / 12.) / f64::from(rate))
                    % std::f64::consts::TAU;
                *s = (0.3 * phase.sin()) as f32;
            }
        }
        if frames + 960 >= start + duration {
            main.music().audio.finished.store(serial, Release);
        }
        listener.capture(0, listener.capture_epoch(), rate, frames, &block, false);
        listener.frames(960);
        main.frames(960);
        frames += 960;
        let status = main.music().status();
        if status.message.starts_with("Verifying MIDI") {
            assert!(
                status.active_pass.is_some(),
                "active pass must be published before its measurements"
            );
        }
        if status.message != prior_status {
            eprintln!("{}", status.message);
            prior_status = status.message.clone();
        }
        if completed == 1 && status.message.starts_with("Locating the low note") {
            second_discovery = true;
        }
        started |= status.running;
        if started && !status.running {
            assert!(status.profile.is_some(), "{}", status.message);
            assert_eq!(
                status
                    .profile
                    .unwrap()
                    .points
                    .iter()
                    .map(|p| p.key)
                    .collect::<Vec<_>>(),
                vec![57, 63, 69]
            );
            let q = main.music().audio.corrected_pitch(60.).unwrap();
            assert!((plant(q) - 60.).abs() * 100. < 2.);
            assert!(!main.music().audio.command().unwrap().gate);
            completed += 1;
            if label == "extension" && completed == 1 {
                main.run(Operation::Calibrate);
                started = false;
                continue;
            }
            if label == "extension" {
                assert!(second_discovery, "fresh calibration must repeat discovery");
                assert_eq!(completed, 2);
            }
            drop(listener);
            drop(main);
            fs::remove_dir_all(dir).unwrap();
            return;
        }
        assert!(main.music().audio.rate.load(Acquire) > 0);
        thread::sleep(Duration::from_millis(12));
    }
    panic!("calibration deadline: {}", main.music().status().message);
}

#[test]
fn unrelated_stationary_tone_never_verifies_a_shallow_quick_retune() {
    use voltmaster_core::correction::*;
    use voltmaster_link::musical::{HeldPoint, Profile};
    let dir = PathBuf::from(format!("/tmp/vm-flat-witness-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    for (e, i) in [(&main, 0), (&listener, 2)] {
        e.set_location(
            Position {
                project: "P".into(),
                live_project: "live".into(),
                branch: "T".into(),
                index: Some(i),
            },
            "fixture".into(),
        );
        e.set_mode(3);
    }
    let grid = CalibrationGrid::new(60, 61, 1).unwrap();
    let settings = Settings::new(grid, 2., 2).unwrap();
    let qs = [40., 60.].map(|x| CommandPitch::new(x).unwrap());
    let pts: Vec<_> = grid
        .keys()
        .zip(qs)
        .map(|(key, q)| {
            let hz = 440. * 2f64.powf((f64::from(key) - 69.) / 12.);
            HeldPoint {
                key,
                command: q.get(),
                pass: 1,
                centre: hz,
                low: hz,
                high: hz,
            }
        })
        .collect();
    main.load_profile(
        Profile::new(
            settings,
            CorrectionCurve::from_knots(grid, &qs, CommandRange::MIDI).unwrap(),
            &pts,
        )
        .unwrap(),
    );
    main.music().audio.rate.store(48000, Release);
    main.run(Operation::Retune);
    let mut active = false;
    let mut frames = 0;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let d = main.music().audio.command().unwrap();
        main.music().audio.started.store(d.serial, Release);
        main.music().audio.finished.store(d.serial, Release);
        let mut buf = [0f32; 960];
        let hz = pts[0].centre;
        for (i, s) in buf.iter_mut().enumerate() {
            *s = (0.2 * (std::f64::consts::TAU * hz * (frames + i as u64) as f64 / 48000.).sin())
                as f32;
        }
        listener.capture(0, listener.capture_epoch(), 48000, frames, &buf, false);
        frames += 960;
        let st = main.music().status();
        active |= st.running;
        if active && !st.running {
            assert!(
                st.profile.is_none(),
                "constant audio was accepted as a retuned oscillator"
            );
            assert!(st.message.contains("test bends"), "{}", st.message);
            break;
        }
        assert!(Instant::now() < until, "{}", st.message);
        thread::sleep(Duration::from_millis(12));
    }
    drop((main, listener));
    fs::remove_dir_all(dir).unwrap();
}
