mod support;
use clack_extensions::{audio_ports::*, note_ports::*};
use clack_host::{events::event_types::MidiEvent, prelude::*};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};
use voltmaster_core::calibration::{CalibrationMode, OutputBounds};
use voltmaster_instrument::Settings;

struct Counted;
thread_local! { static COUNT:Cell<Option<usize>>=const{Cell::new(None)}; }
#[global_allocator]
static ALLOC: Counted = Counted;
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        COUNT.with(|c| c.set(c.get().map(|v| v + 1)));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        COUNT.with(|c| c.set(c.get().map(|v| v + 1)));
        unsafe { System.dealloc(p, l) }
    }
}
fn render(
    p: &mut StartedPluginAudioProcessor<()>,
    input: &mut [f32],
    out: &mut [f32],
    ev: InputEvents,
    clock: u64,
) {
    render_input(p, Some(input), out, ev, clock);
}
fn render_input(
    p: &mut StartedPluginAudioProcessor<()>,
    input: Option<&mut [f32]>,
    out: &mut [f32],
    ev: InputEvents,
    clock: u64,
) {
    render_events(p, input, out, ev, clock, &mut OutputEvents::void());
}
fn render_events(
    p: &mut StartedPluginAudioProcessor<()>,
    input: Option<&mut [f32]>,
    out: &mut [f32],
    ev: InputEvents,
    clock: u64,
    output_events: &mut OutputEvents,
) {
    let mut ins = AudioPorts::with_capacity(1, 1);
    let mut outs = AudioPorts::with_capacity(1, 1);
    let i = ins.with_input_buffers(input.map(|input| AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_input_only([InputChannel::variable(input)].into_iter()),
    }));
    let mut o = outs.with_output_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_output_only([out].into_iter()),
    }]);
    COUNT.with(|c| c.set(Some(0)));
    let r = p.process(&i, &mut o, &ev, output_events, Some(clock), None);
    assert_eq!(
        COUNT.with(|c| c.replace(None)),
        Some(0),
        "real-time allocation or deallocation"
    );
    assert_eq!(r.unwrap(), ProcessStatus::Continue);
}

#[test]
fn exported_instrument_calibrates_the_return_then_plays_the_verified_table() {
    let (mut plugin, control) = support::instance();
    {
        let h = plugin.plugin_handle();
        let a = h.get_extension::<PluginAudioPorts>().unwrap();
        for input in [true, false] {
            assert_eq!(a.count(&h, input), 1);
            let mut buf = AudioPortInfoBuffer::default();
            let info = a.get(&h, 0, input, &mut buf).unwrap();
            assert_eq!(info.channel_count, 1);
            assert_eq!(info.flags.contains(AudioPortFlags::IS_MAIN), !input);
            assert_eq!(info.in_place_pair, None);
        }
        assert_eq!(
            h.get_extension::<PluginNotePorts>()
                .unwrap()
                .count(&h, true),
            1
        );
    }
    let mut processor = plugin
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
    let mut signal = [0.5; 512];
    let mut out = [f32::NAN; 512];
    render(
        &mut processor,
        &mut signal,
        &mut out,
        InputEvents::empty(),
        0,
    );
    assert!(out.iter().all(|&v| v == 0.));
    control
        .configure(Settings {
            low: 48,
            high: 72,
            step: 12,
            bounds: Some(OutputBounds::new(-0.5, 0.5).unwrap()),
            settle_ms: 25,
            ..Settings::default()
        })
        .unwrap();
    control.start(CalibrationMode::Calibrate).unwrap();
    {
        use clack_extensions::gui::{GuiApiType, GuiConfiguration, PluginGui};
        let h = plugin.plugin_handle();
        let gui = h.get_extension::<PluginGui>().unwrap();
        gui.create(
            &h,
            GuiConfiguration {
                api_type: GuiApiType::COCOA,
                is_floating: false,
            },
        )
        .unwrap();
        gui.destroy(&h);
        assert!(control.snapshot().running);
    }
    let mut phase = 0.31_f64;
    let mut clock = 512u64;
    let mut last = 0_f32;
    let mut issued = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(25);
    for n in [127, 512, 241, 89].into_iter().cycle() {
        assert!(
            Instant::now() < deadline,
            "clock {clock}, {:?}",
            control.snapshot()
        );
        let u = f64::from(last);
        let hz = 440. * 2_f64.powf((61. + 49. * u + 3. * u * u - 69.) / 12.);
        for sample in &mut signal[..n] {
            phase = (phase + std::f64::consts::TAU * hz / 48000.) % std::f64::consts::TAU;
            *sample = (0.42 * phase.sin()) as f32;
        }
        let note = [MidiEvent::new(1, 0, [0x90, 69, 100])];
        render(
            &mut processor,
            &mut signal[..n],
            &mut out[..n],
            InputEvents::from_buffer(&note),
            clock,
        );
        if out[0] != last && out[..n].iter().all(|v| *v == out[0]) {
            issued.push((clock, out[0]));
        }
        last = out[n - 1];
        clock += n as u64;
        assert!(out[..n].iter().all(|v| (-0.5..=0.5).contains(v)));
        if !control.snapshot().running {
            break;
        }
        // Virtual time is faster than real time. Give the independent worker time to analyse.
        std::thread::sleep(Duration::from_micros(650));
    }
    let view = control.snapshot();
    assert!(view.calibrated, "{view:?}");
    assert!(view.rows.len() >= 3 && view.rows.len().is_multiple_of(3));
    for sweep in view.rows.chunks(3) {
        assert_eq!(
            sweep.iter().map(|r| r.key).collect::<Vec<_>>(),
            [48, 60, 72]
        );
    }
    for (i, row) in view.rows.iter().enumerate() {
        let (start, cv) = issued[i];
        assert_eq!(row.output, cv);
        assert!(row.first_frame >= start + 1200);
        if let Some((end, _)) = issued.get(i + 1) {
            assert!(row.end_frame <= *end);
        }
    }
    let last_rows = &view.rows[view.rows.len() - 3..];
    assert!(last_rows.iter().all(|r| r.in_tolerance));
    let notes = [MidiEvent::new(7, 0, [0x90, 48, 100])];
    render(
        &mut processor,
        &mut signal,
        &mut out,
        InputEvents::from_buffer(&notes),
        clock,
    );
    assert_eq!(&out[7..], &[last_rows[0].output; 505]);
    let u = f64::from(out[7]);
    assert!((61. + 49. * u + 3. * u * u - 48.).abs() * 100. <= 2.);
    let mut saved = Vec::new();
    {
        let h = plugin.plugin_handle();
        h.get_extension::<clack_extensions::state::PluginState>()
            .expect("project state")
            .save(&h, &mut saved)
            .unwrap();
    }
    control.start(CalibrationMode::Recalibrate).unwrap();
    control.cancel();
    render(
        &mut processor,
        &mut signal,
        &mut out,
        InputEvents::from_buffer(&notes),
        clock + 512,
    );
    assert_eq!(out, [0.; 512]);
    assert!(!control.snapshot().calibrated);
    {
        let h = plugin.plugin_handle();
        h.get_extension::<clack_extensions::state::PluginState>()
            .unwrap()
            .load(&h, &mut &saved[..])
            .unwrap();
    }
    assert!(control.snapshot().calibrated);
    assert_eq!(control.snapshot().rows, *last_rows);
    render(
        &mut processor,
        &mut signal,
        &mut out,
        InputEvents::empty(),
        clock + 1024,
    );
    assert_eq!(out, [0.; 512]);
    render(
        &mut processor,
        &mut signal,
        &mut out,
        InputEvents::from_buffer(&notes),
        clock + 1536,
    );
    assert_eq!(&out[..7], &[0.; 7]);
    assert_eq!(out[7], last_rows[0].output);
    use clack_host::events::event_types::{NoteExpressionEvent, NoteExpressionType, NoteOnEvent};
    for (i, before) in [true, false].into_iter().enumerate() {
        let addr = Pckn::from_raw(0, 0, 48, 80 + i as i32);
        let on = NoteOnEvent::new(3, addr, 1.);
        let tune = NoteExpressionEvent::new(3, addr, NoteExpressionType::Tuning, 12.);
        let events = if before {
            [tune.as_unknown(), on.as_unknown()]
        } else {
            [on.as_unknown(), tune.as_unknown()]
        };
        render(
            &mut processor,
            &mut signal,
            &mut out,
            InputEvents::from_buffer(&events),
            clock + 2048 + i as u64 * 512,
        );
        assert_eq!(
            &out[3..],
            &[last_rows[1].output; 509],
            "tuning precedes note {before}"
        );
    }
    use clack_host::events::{
        event_types::{NoteChokeEvent, NoteOffEvent},
        io::EventBuffer,
        spaces::CoreEventSpace,
    };
    let first = NoteOffEvent::new(3, Pckn::from_raw(0, 0, 48, 80), 0.);
    let second = NoteChokeEvent::new(11, Pckn::from_raw(0, 0, 48, 81));
    let mut ends = EventBuffer::with_capacity(8);
    render_events(
        &mut processor,
        Some(&mut signal),
        &mut out,
        InputEvents::from_buffer(&(&first, &second)),
        clock + 3072,
        &mut OutputEvents::from_buffer(&mut ends),
    );
    let released: Vec<_> = ends
        .iter()
        .filter_map(|e| match e.as_core_event() {
            Some(CoreEventSpace::NoteEnd(end)) => {
                Some((end.header().time(), end.pckn().raw_note_id()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(released, [(3, 80), (11, 81)]);
    control
        .configure(Settings {
            bounds: Some(OutputBounds::new(-0.1, 0.1).unwrap()),
            ..control.snapshot().settings
        })
        .unwrap();
    {
        let h = plugin.plugin_handle();
        assert!(
            h.get_extension::<clack_extensions::state::PluginState>()
                .unwrap()
                .load(&h, &mut &saved[..])
                .is_err()
        );
    }
    assert!(!control.snapshot().calibrated);
    plugin.deactivate(processor.stop_processing());
}

#[test]
fn unplayed_native_note_ends_and_unexpected_stereo_channel_is_silent() {
    use clack_host::events::{event_types::NoteOnEvent, io::EventBuffer, spaces::CoreEventSpace};
    let (mut plugin, _) = support::instance();
    let mut p = plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.,
                min_frames_count: 1,
                max_frames_count: 16,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap();
    let note = NoteOnEvent::new(3, Pckn::from_raw(0, 2, 60, 36), 1.);
    let mut ins = AudioPorts::with_capacity(1, 1);
    let mut outs = AudioPorts::with_capacity(1, 2);
    let mut signal = [0.6; 16];
    let mut left = [0.6; 16];
    let mut right = [0.6; 16];
    let i = ins.with_input_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_input_only(
            [InputChannel::variable(&mut signal)].into_iter(),
        ),
    }]);
    let mut o = outs.with_output_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_output_only(
            [left.as_mut_slice(), right.as_mut_slice()].into_iter(),
        ),
    }]);
    let mut ends = EventBuffer::with_capacity(4);
    p.process(
        &i,
        &mut o,
        &InputEvents::from_buffer(&note),
        &mut OutputEvents::from_buffer(&mut ends),
        Some(0),
        None,
    )
    .unwrap();
    assert_eq!(right, [0.; 16]);
    assert_eq!(left, [0.; 16]);
    assert!(
        matches!(ends.get(0).and_then(|e|e.as_core_event()),Some(CoreEventSpace::NoteEnd(n)) if n.pckn()==note.pckn() && n.header().time()==3)
    );
    plugin.deactivate(p.stop_processing());
}

#[test]
fn first_duplex_callback_cannot_measure_the_command_it_is_about_to_output() {
    let (mut plugin, c) = support::instance();
    c.configure(Settings {
        low: 48,
        high: 72,
        step: 12,
        settle_ms: 100,
        bounds: Some(OutputBounds::new(-0.5, 0.5).unwrap()),
        ..Settings::default()
    })
    .unwrap();
    let mut p = plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.,
                min_frames_count: 1,
                max_frames_count: 48000,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap();
    c.start(CalibrationMode::Calibrate).unwrap();
    let tone = |hz: f64| {
        (0..48000)
            .map(|i| (0.5 * (std::f64::consts::TAU * hz * f64::from(i) / 48000.).sin()) as f32)
            .collect::<Vec<_>>()
    };
    let mut old = tone(220.);
    let mut new = tone(330.);
    let mut out = vec![0.; 48000];
    render(&mut p, &mut old, &mut out, InputEvents::empty(), 0);
    render(&mut p, &mut new, &mut out, InputEvents::empty(), 48000);
    let timeout = Instant::now() + Duration::from_secs(5);
    loop {
        let view = c.snapshot();
        if let Some(row) = view.rows.first() {
            assert!(
                (row.centre - 330.).abs() < 0.02,
                "accepted {} Hz at {}",
                row.centre,
                row.first_frame
            );
            assert!(row.first_frame >= 48000 + 4800);
            break;
        }
        assert!(Instant::now() < timeout);
        std::thread::sleep(Duration::from_millis(4));
    }
    c.cancel();
    plugin.deactivate(p.stop_processing());
}

#[test]
fn subnormal_return_samples_display_as_silence_and_leave_pitch_at_zero() {
    let (mut plugin, control) = support::instance();
    let mut p = plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.,
                min_frames_count: 1,
                max_frames_count: 128,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap();
    let mut input = [-f32::from_bits(0x7fffff); 128];
    let mut out = [1.; 128];
    render(&mut p, &mut input, &mut out, InputEvents::empty(), 0);
    assert_eq!(control.snapshot().peak, 0.);
    assert_eq!(out, [0.; 128]);
    input.fill(-0.6);
    render(&mut p, &mut input, &mut out, InputEvents::empty(), 128);
    assert_eq!(control.snapshot().peak, 0.6);
    plugin.deactivate(p.stop_processing());
    assert_eq!(control.snapshot().peak, 0.);
}

#[test]
fn disconnected_return_and_interrupted_audio_both_drop_the_trial_output() {
    let (mut plugin, control) = support::instance();
    control
        .configure(Settings {
            bounds: Some(OutputBounds::new(-0.2, 0.4).unwrap()),
            settle_ms: 0,
            ..Settings::default()
        })
        .unwrap();
    let mut processor = plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.,
                min_frames_count: 1,
                max_frames_count: 2048,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap();
    let mut out = [0.; 2048];
    let mut clock = 0;
    control.start(CalibrationMode::Calibrate).unwrap();
    let wall = Instant::now() + Duration::from_secs(10);
    while control.snapshot().running {
        assert!(
            Instant::now() < wall,
            "missing audio did not reach its deadline"
        );
        render_input(&mut processor, None, &mut out, InputEvents::empty(), clock);
        clock += 2048;
        std::thread::sleep(Duration::from_micros(150));
    }
    let lost = control.snapshot();
    assert!(!lost.calibrated);
    assert!(
        lost.status.contains("No oscillator signal"),
        "{}",
        lost.status
    );
    render_input(&mut processor, None, &mut out, InputEvents::empty(), clock);
    clock += 2048;
    assert_eq!(out, [0.; 2048]);
    control.start(CalibrationMode::Calibrate).unwrap();
    render_input(&mut processor, None, &mut out, InputEvents::empty(), clock);
    assert_ne!(out[0], 0.);
    render_input(
        &mut processor,
        None,
        &mut out,
        InputEvents::empty(),
        clock + 4096,
    );
    assert_eq!(out, [0.; 2048]);
    assert!(control.snapshot().status.contains("interrupted"));
    plugin.deactivate(processor.stop_processing());
}
