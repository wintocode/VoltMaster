use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};
use voltmaster_link::{
    Endpoint, Role,
    location::{Position, Relation, relation},
};

fn position(track: &str, index: u32) -> Position {
    Position {
        project: "projectA".into(),
        live_project: "test engine / active project A".into(),
        branch: track.into(),
        index: Some(index),
    }
}

#[test]
fn copied_project_ids_do_not_identify_a_live_project() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-copies-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    let mut a = position("copied-track", 0);
    let mut b = position("copied-track", 2);
    a.live_project.clear();
    b.live_project.clear();
    main.set_location(a, "First open copy".into());
    listener.set_location(b, "Second open copy".into());
    main.set_mode(2);
    listener.set_mode(2);
    wait_for(|| {
        main.view().location == "First open copy" && listener.view().location == "Second open copy"
    });
    thread::sleep(Duration::from_millis(450));
    assert!(main.view().peer.is_none() && listener.view().peer.is_none());
    listener.confirm_listener(main.view().code);
    wait_for(|| main.view().peer.is_some() && listener.view().peer.is_some());
    assert!(main.view().manual && listener.view().manual);
    drop((main, listener));
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn match_uses_serial_location_and_rejects_wrong_order() {
    let a = position("a", 0);
    assert_eq!(relation(&a, &position("b", 2)), Relation::Incompatible);
    assert_eq!(relation(&a, &position("a", 0)), Relation::Incompatible);
    assert_eq!(relation(&a, &position("a", 2)), Relation::Downstream);
    assert_eq!(relation(&a, &Position::default()), Relation::Unknown);
}

#[test]
fn listener_process() {
    let Ok(dir) = std::env::var("VM_TEST_LINK_DIR") else {
        return;
    };
    let track = std::env::var("VM_TEST_TRACK").unwrap();
    let hz: f64 = std::env::var("VM_TEST_HZ").unwrap().parse().unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.into()).unwrap();
    l.set_location(position(&track, 2), "Same display name".into());
    l.set_mode(2);
    println!("LISTENER_READY");
    for i in 0..1200 {
        if l.directory().join("stop").exists() {
            return;
        }
        let first = i * 480;
        let samples: [f32; 480] = std::array::from_fn(|j| {
            (0.2 * (std::f64::consts::TAU * hz * (first + j as u64) as f64 / 48000.).sin()) as f32
        });
        l.capture(0, l.capture_epoch(), 48000, first, &samples, false);
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for(mut test: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !test() {
        assert!(Instant::now() < until, "pairing deadline");
        thread::sleep(Duration::from_millis(15));
    }
}
#[test]
fn isolated_mains_reject_each_others_trial() {
    let dir = std::env::temp_dir().join(format!("vmlink-test-{}", std::process::id()));
    let dir = std::path::PathBuf::from("/tmp").join(dir.file_name().unwrap());
    let a = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let b = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    a.set_location(position("a", 0), "Same display name".into());
    b.set_location(position("b", 0), "Same display name".into());
    a.set_mode(2);
    b.set_mode(2);
    let mut children = Vec::new();
    for (track, hz) in [("a", "220"), ("b", "330")] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "listener_process", "--nocapture"])
            .env("VM_TEST_LINK_DIR", &dir)
            .env("VM_TEST_TRACK", track)
            .env("VM_TEST_HZ", hz)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stdout = BufReader::new(stdout);
        assert!(
            (&mut stdout)
                .lines()
                .map_while(Result::ok)
                .any(|s| s.contains("LISTENER_READY"))
        );
        children.push((child, stdout));
    }
    let near = |v: Option<f64>, want: f64| v.is_some_and(|x| (x - want).abs() < 0.05);
    wait_for(|| near(a.view().received_hz, 220.) && near(b.view().received_hz, 330.));
    assert_ne!(a.view().peer, b.view().peer);
    a.set_location(position("unrouted", 0), "Moved".into());
    wait_for(|| a.view().received_hz.is_none() && near(b.view().received_hz, 330.));
    fs::write(dir.join("stop"), []).unwrap();
    for (mut child, _reader) in children {
        assert!(child.wait().unwrap().success());
    }
    drop((a, b));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manual_confirmation_expires_at_the_next_run_and_rejects_another_track() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-manual-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    let mpos = position("a", 0);
    main.set_location(mpos.clone(), "Main".into());
    listener.set_location(position("b", 2), "Other track".into());
    main.set_mode(2);
    listener.set_mode(2);
    wait_for(|| main.view().location == "Main");
    listener.confirm_listener(main.view().code);
    thread::sleep(Duration::from_millis(120));
    assert!(main.view().peer.is_none());
    listener.set_location(Position::default(), "Unavailable".into());
    listener.confirm_listener(main.view().code);
    wait_for(|| main.view().peer.is_some());
    main.set_mode(2);
    wait_for(|| main.view().peer.is_none() && listener.view().peer.is_none());
    listener.confirm_listener(main.view().code);
    wait_for(|| main.view().peer.is_some());
    drop((listener, main));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moved_listener_does_not_publish_the_previous_tracks_audio() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-move-{}", std::process::id()));
    let a = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let b = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    a.set_location(position("a", 0), "A".into());
    b.set_location(position("b", 0), "B".into());
    l.set_location(position("a", 2), "A Listener".into());
    a.set_mode(2);
    b.set_mode(2);
    l.set_mode(2);
    wait_for(|| a.view().peer.is_some());
    let wave: Vec<_> = (0..12000)
        .map(|i| (0.2 * (std::f64::consts::TAU * 220. * f64::from(i) / 48000.).sin()) as f32)
        .collect();
    let epoch = l.activate();
    l.capture(0, epoch, 48000, 0, &wave, false);
    wait_for(|| a.view().received_hz.is_some());
    l.set_location(position("b", 2), "B Listener".into());
    l.capture(0, epoch, 48000, 12000, &wave, false);
    wait_for(|| b.view().peer.is_some());
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        assert!(
            b.view().received_hz.is_none(),
            "a new pair displayed samples from before the move"
        );
        thread::sleep(Duration::from_millis(5));
    }
    drop((l, a, b));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_performance_target_waits_for_new_listener_audio() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-target-{}", std::process::id()));
    let a = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    a.set_location(position("a", 0), "main".into());
    l.set_location(position("a", 2), "listener".into());
    a.set_mode(3);
    l.set_mode(3);
    a.music().audio.set_target(Some(57.));
    wait_for(|| a.view().peer.is_some());
    let mut frame = 0;
    wait_for(|| {
        let buf: [f32; 960] = std::array::from_fn(|j| {
            (0.2 * (std::f64::consts::TAU * 220. * (frame + j as u64) as f64 / 48000.).sin()) as f32
        });
        l.capture(0, l.capture_epoch(), 48000, frame, &buf, false);
        frame += 960;
        a.view().received_hz.is_some()
    });
    a.music().audio.set_target(Some(61.));
    assert!(a.view().received_hz.is_none());
    thread::sleep(Duration::from_millis(160));
    assert!(a.view().received_hz.is_none());
    drop((a, l));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inserting_upstream_devices_and_renaming_preserve_the_confirmed_pair() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-reindex-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    let at = |index| {
        let mut at = position("same-track", index);
        at.live_project.clear();
        at
    };
    main.set_location(at(0), "Before insertion".into());
    listener.set_location(at(2), "Before insertion".into());
    main.set_mode(3);
    listener.set_mode(3);
    wait_for(|| main.view().code != 0 && !listener.view().senders.is_empty());
    listener.confirm_listener(main.view().code);
    wait_for(|| main.view().peer.is_some() && listener.view().peer.is_some());
    main.set_location(at(1), "After insertion".into());
    listener.set_location(at(3), "After insertion".into());
    wait_for(|| {
        main.view().location == "After insertion" && listener.view().location == "After insertion"
    });
    assert!(
        main.view().peer.is_some() && listener.view().peer.is_some(),
        "renumbering revoked the confirmed pair"
    );
    main.set_location(at(4), "Wrong device order".into());
    wait_for(|| main.view().peer.is_none() && listener.view().peer.is_none());
    main.set_location(at(1), "Restored device order".into());
    wait_for(|| main.view().peer.is_some() && listener.view().peer.is_some());
    listener.set_location(
        position("another-track", 3),
        "Moved to another track".into(),
    );
    wait_for(|| main.view().peer.is_none() && listener.view().peer.is_none());
    drop((main, listener));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn main_connects_listener_without_opening_its_editor() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-main-connect-{}", std::process::id()));
    let m = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    let at = |index| {
        let mut p = position("a", index);
        p.live_project.clear();
        p
    };
    m.set_location(at(0), "Project / Track / Voltmaster".into());
    l.set_location(at(2), "Projet é / Synthèse / Listener".into());
    m.set_mode(3);
    l.set_mode(3);
    wait_for(|| m.view().listeners.len() == 1);
    let candidate = m.view().listeners[0].clone();
    assert_eq!(candidate.location, "Projet é / Synthèse / Listener");
    assert_eq!(candidate.id.len(), 32);
    assert!(m.view().peer.is_none());
    m.connect_listener(candidate.code);
    wait_for(|| m.view().peer.is_some() && l.view().peer.is_some());
    assert!(m.view().manual);
    drop((m, l));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn main_can_replace_a_departed_listener_without_a_listener_button() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-replace-{}", std::process::id()));
    let m = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    m.set_mode(3);
    l.set_mode(3);
    wait_for(|| m.view().listeners.len() == 1);
    m.connect_listener(m.view().listeners[0].code);
    wait_for(|| m.view().peer.is_some());
    drop(l);
    wait_for(|| m.view().peer.is_none());
    let replacement = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    replacement.set_mode(3);
    wait_for(|| m.view().listeners.len() == 1);
    m.connect_listener(m.view().listeners[0].code);
    wait_for(|| m.view().peer.is_some() && replacement.view().peer.is_some());
    drop((m, replacement));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn full_candidate_identity_cannot_be_replaced_by_a_short_code_collision() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-candidate-{}", std::process::id()));
    let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    main.set_mode(3);
    listener.set_mode(3);
    wait_for(|| main.view().listeners.len() == 1);
    let candidate = main.view().listeners[0].clone();
    let mut wrong = candidate.clone();
    wrong.id = "ffffffffffffffffffffffffffffffff".into();
    main.connect_candidate(&wrong);
    thread::sleep(Duration::from_millis(350));
    assert!(main.view().peer.is_none());
    let mut stale = candidate.clone();
    stale.version += 1;
    main.connect_candidate(&stale);
    thread::sleep(Duration::from_millis(350));
    assert!(main.view().peer.is_none());
    main.connect_candidate(&candidate);
    wait_for(|| main.view().peer.as_ref() == Some(&candidate.id));
    drop((main, listener));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stale_gui_selection_cannot_interrupt_another_mains_pair() {
    let dir = std::path::PathBuf::from(format!("/tmp/vmlink-occupied-{}", std::process::id()));
    let a = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let b = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
    let l = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
    a.set_mode(3);
    b.set_mode(3);
    l.set_mode(3);
    wait_for(|| a.view().listeners.len() == 1 && b.view().listeners.len() == 1);
    let stale = b.view().listeners[0].clone();
    a.connect_candidate(&a.view().listeners[0]);
    wait_for(|| a.view().peer.is_some() && l.view().peer.is_some());
    b.connect_candidate(&stale);
    thread::sleep(Duration::from_millis(650));
    assert!(b.view().listeners.is_empty());
    assert!(b.view().peer.is_none());
    assert!(a.view().peer.is_some() && l.view().peer.is_some());
    drop((a, b, l));
    fs::remove_dir_all(dir).unwrap();
}
