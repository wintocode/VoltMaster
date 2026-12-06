#[path = "../../../tests/support/paired_host.rs"]
#[allow(dead_code)]
mod host;
use clack_extensions::state::PluginState;
use clack_host::{
    events::{event_types::*, io::EventBuffer, spaces::CoreEventSpace},
    prelude::*,
};
use voltmaster_core::{calibration::CalibrationGrid, correction::*};
use voltmaster_link::musical::{HeldPoint, Profile, Settings};

#[test]
fn recalled_curve_plays_one_held_note_corrects_its_bend_and_preserves_its_release() {
    let entry = unsafe {
        PluginEntry::load_from_raw(&voltmaster_note_fx::clap_entry, c"/VoltMaster Note FX.clap")
    }
    .unwrap();
    let mut plugin = host::instance(entry, c"org.voltmaster.note-fx");
    let grid = CalibrationGrid::new(60, 64, 2).unwrap();
    let knots = [59.75, 62.5, 65.].map(|v| CommandPitch::new(v).unwrap());
    let points: Vec<_> = grid
        .keys()
        .zip(knots)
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
    let profile = Profile::new(
        Settings::new(grid, 2., 8).unwrap(),
        CorrectionCurve::from_knots(grid, &knots, CommandRange::MIDI).unwrap(),
        &points,
    )
    .unwrap();
    let h = plugin.plugin_handle();
    h.get_extension::<PluginState>()
        .unwrap()
        .load(&h, &mut profile.encode().as_slice())
        .unwrap();
    let mut processor = host::activate(&mut plugin);
    let id = Pckn::new(0u16, 3u16, 60u16, 41u32);
    let mut incoming = EventBuffer::new();
    incoming.push(&NoteOnEvent::new(2, id, 0.7));
    incoming.push(&NoteExpressionEvent::new(
        8,
        id,
        NoteExpressionType::Tuning,
        -0.5,
    ));
    incoming.push(&NoteExpressionEvent::new(
        10,
        id,
        NoteExpressionType::Tuning,
        5.,
    ));
    incoming.push(&NoteExpressionEvent::new(
        17,
        id,
        NoteExpressionType::Tuning,
        1.,
    ));
    incoming.push(&NoteExpressionEvent::new(
        24,
        id,
        NoteExpressionType::Pressure,
        0.5,
    ));
    incoming.push(&NoteOffEvent::new(45, id, 0.25));
    let mut out = EventBuffer::new();
    processor
        .process(
            &unsafe { InputAudioBuffers::from_raw_buffers(&[], 64) },
            &mut OutputAudioBuffers::empty(),
            &InputEvents::from_buffer(&incoming),
            &mut OutputEvents::from_buffer(&mut out),
            None,
            None,
        )
        .unwrap();
    let mut tunings = Vec::new();
    let mut ons = 0;
    let mut offs = 0;
    let mut pressures = 0;
    for e in out.iter() {
        match e.as_core_event().unwrap() {
            CoreEventSpace::NoteOn(n) => {
                assert_eq!(n.pckn(), id);
                ons += 1
            }
            CoreEventSpace::NoteOff(n) => {
                assert_eq!((n.pckn(), e.header().time()), (id, 45));
                offs += 1
            }
            CoreEventSpace::NoteExpression(n)
                if n.expression_type() == Some(NoteExpressionType::Tuning) =>
            {
                assert_eq!(n.pckn(), id);
                tunings.push((e.header().time(), n.value()));
            }
            CoreEventSpace::NoteExpression(_) => pressures += 1,
            _ => {}
        }
    }
    assert_eq!((ons, offs, pressures), (1, 1, 1));
    assert_eq!(tunings, [(2, -0.25), (8, -0.9375), (10, 6.25), (17, 1.125)]);
}
