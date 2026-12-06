mod support;
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use voltmaster_core::calibration::{CalibrationMode, OutputBounds};
use voltmaster_instrument::Settings;

#[test]
fn the_point_report_retains_both_sides_of_an_asymmetric_pitch_excursion() {
    let row = voltmaster_instrument::Row {
        pass: 2,
        key: 69,
        output: 0.,
        centre: 440.,
        low: 440. * 2f64.powf(-1.9 / 1200.),
        high: 440. * 2f64.powf(0.6 / 1200.),
        observations: 6,
        first_frame: 100,
        end_frame: 40000,
        error: Some(0.),
        in_tolerance: true,
        issue: None,
    };
    let (low, high) = row.observed_cents().unwrap();
    assert!((low + 1.9).abs() < 1e-8 && (high - 0.6).abs() < 1e-8);
}

#[test]
fn embedded_editor_reopens_and_range_edits_always_land_on_the_grid() {
    use clack_extensions::gui::{GuiApiType, GuiConfiguration, PluginGui};
    let (mut p, c) = support::instance();
    let h = p.plugin_handle();
    let gui = h
        .get_extension::<PluginGui>()
        .expect("embedded VoltMaster editor");
    let config = GuiConfiguration {
        api_type: GuiApiType::COCOA,
        is_floating: false,
    };
    for _ in 0..3 {
        gui.create(&h, config).unwrap();
        assert!(gui.get_size(&h).unwrap().height >= 480);
        gui.destroy(&h);
    }
    let s = Settings::default().with_step(7).with_low(118);
    assert_eq!((s.low, s.high, s.step), (118, 125, 7));
    c.configure(s).unwrap();
    assert!(c.start(CalibrationMode::Calibrate).is_err());
    assert_eq!(c.snapshot().output, 0.);
}

#[test]
fn settings_round_trip_through_the_clap_stream_and_bad_streams_are_atomic() {
    let (mut a, ctrl) = support::instance();
    let edited = Settings {
        low: 39,
        high: 69,
        step: 5,
        passes: 13,
        tolerance: 4.5,
        bounds: Some(OutputBounds::new(-0.4, 0.7).unwrap()),
        settle_ms: 137,
    };
    ctrl.configure(edited).unwrap();
    assert_eq!(ctrl.snapshot().report_tolerance, edited.tolerance);
    let h = a.plugin_handle();
    let ext = h
        .get_extension::<PluginState>()
        .expect("CLAP project state");
    let mut bytes = Vec::new();
    ext.save(&h, &mut bytes).unwrap();
    let (mut b, other) = support::instance();
    other
        .configure(Settings {
            bounds: Some(OutputBounds::new(-0.7, 0.2).unwrap()),
            ..Settings::default()
        })
        .unwrap();
    let h = b.plugin_handle();
    let ext = h.get_extension::<PluginState>().unwrap();
    ext.load(&h, &mut &bytes[..]).unwrap();
    let mut expected = edited;
    expected.bounds = Some(OutputBounds::new(-0.4, 0.2).unwrap());
    assert_eq!(other.snapshot().settings, expected);
    assert_eq!(other.snapshot().report_tolerance, edited.tolerance);
    assert!(!other.snapshot().calibrated);
    for corrupt in [
        vec![0; 64],
        bytes[..bytes.len() - 1].to_vec(),
        [bytes.as_slice(), &[3]].concat(),
    ] {
        assert!(ext.load(&h, &mut &corrupt[..]).is_err());
        assert_eq!(other.snapshot().settings, expected);
    }
}

#[test]
fn saving_a_run_recalls_zero_and_suspension_discards_pending_commands() {
    let (mut p, c) = support::instance();
    let cfg = Settings {
        bounds: Some(OutputBounds::new(-0.25, 0.5).unwrap()),
        ..Settings::default()
    };
    c.configure(cfg).unwrap();
    let dsp = p
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.,
                min_frames_count: 1,
                max_frames_count: 512,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap();
    c.start(CalibrationMode::Calibrate).unwrap();
    let mut bytes = Vec::new();
    {
        let h = p.plugin_handle();
        h.get_extension::<PluginState>()
            .expect("CLAP project state")
            .save(&h, &mut bytes)
            .unwrap();
    }
    p.deactivate(dsp.stop_processing());
    let view = c.snapshot();
    assert!(!view.running && !view.calibrated);
    assert!(view.status.to_lowercase().contains("interrupt"));
    let (mut restored, ctrl) = support::instance();
    let h = restored.plugin_handle();
    h.get_extension::<PluginState>()
        .unwrap()
        .load(&h, &mut &bytes[..])
        .unwrap();
    let view = ctrl.snapshot();
    assert!(!view.running && !view.calibrated);
    assert_eq!(view.settings, cfg);
    assert_eq!(view.output, 0.);
}
