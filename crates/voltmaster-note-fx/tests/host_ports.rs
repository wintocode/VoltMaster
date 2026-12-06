#[path = "../../../tests/support/paired_host.rs"]
mod host;
use clack_extensions::note_ports::*;
use clack_extensions::state::PluginState;
use clack_host::{
    events::{event_types::*, io::EventBuffer, spaces::CoreEventSpace},
    prelude::*,
};

#[test]
fn held_a4_plus_fifty_cents() {
    let entry = unsafe {
        PluginEntry::load_from_raw(&voltmaster_note_fx::clap_entry, c"/VoltMaster Note FX.clap")
    }
    .unwrap();
    let mut plugin = host::instance(entry, c"org.voltmaster.note-fx");
    let h = plugin.plugin_handle();
    let ports = h.get_extension::<PluginNotePorts>().unwrap();
    for input in [true, false] {
        assert_eq!(ports.count(&h, input), 1);
    }
    host::arm(&mut plugin, 1);
    let mut processor = host::activate(&mut plugin);
    let id = Pckn::new(0u16, 2u16, 69u16, 77u32);
    let on = [NoteOnEvent::new(19, id, 0.8)];
    let mut trace = Vec::new();
    let mut result = EventBuffer::new();
    for block in 0_u64..50 {
        let events = if block == 0 {
            InputEvents::from_buffer(&on)
        } else {
            InputEvents::empty()
        };
        // A note-only CLAP receives a frame count even with zero audio ports.
        let input = unsafe { InputAudioBuffers::from_raw_buffers(&[], 1024) };
        let mut output = OutputAudioBuffers::empty();
        result.clear();
        processor
            .process(
                &input,
                &mut output,
                &events,
                &mut OutputEvents::from_buffer(&mut result),
                Some(block * 1024),
                None,
            )
            .unwrap();
        for event in result.iter() {
            let t = block * 1024 + event.header().time() as u64;
            match event.as_core_event().unwrap() {
                CoreEventSpace::NoteOn(n) => {
                    assert_eq!(n.pckn(), id);
                    trace.push((t, 0.0));
                }
                CoreEventSpace::NoteExpression(e) => {
                    assert_eq!(e.pckn(), id);
                    assert_eq!(e.expression_type(), Some(NoteExpressionType::Tuning));
                    trace.push((t, e.value()));
                }
                _ => panic!("unexpected event"),
            }
        }
    }
    assert_eq!(trace, [(19, 0.0), (48019, 0.5)]);
}

#[test]
fn previous_routing_project_opens_as_uncalibrated_without_emitting_bench_notes() {
    let entry = unsafe {
        PluginEntry::load_from_raw(&voltmaster_note_fx::clap_entry, c"/VoltMaster Note FX.clap")
    }
    .unwrap();
    let mut plugin = host::instance(entry, c"org.voltmaster.note-fx");
    let handle = plugin.plugin_handle();
    handle
        .get_extension::<PluginState>()
        .unwrap()
        .load(&handle, &mut b"VMB1\x01".as_slice())
        .unwrap();
    let mut saved = Vec::new();
    handle
        .get_extension::<PluginState>()
        .unwrap()
        .save(&handle, &mut saved)
        .unwrap();
    assert!(saved.starts_with(b"VoltMaster-Note-Setup-1"));
    let mut p = host::activate(&mut plugin);
    let id = Pckn::new(0u16, 0u16, 69u16, 3u32);
    let mut out = EventBuffer::new();
    p.process(
        &unsafe { InputAudioBuffers::from_raw_buffers(&[], 128) },
        &mut OutputAudioBuffers::empty(),
        &InputEvents::from_buffer(&[NoteOnEvent::new(2, id, 1.)]),
        &mut OutputEvents::from_buffer(&mut out),
        None,
        None,
    )
    .unwrap();
    assert_eq!(out.len(), 0);
}

#[test]
fn stopped_or_reset_held_note_retries_its_release_before_rearming() {
    for reset in [false, true] {
        let entry = unsafe {
            PluginEntry::load_from_raw(&voltmaster_note_fx::clap_entry, c"/VoltMaster Note FX.clap")
        }
        .unwrap();
        let mut plugin = host::instance(entry, c"org.voltmaster.note-fx");
        host::arm(&mut plugin, 1);
        let mut processor = host::activate(&mut plugin);
        let id = Pckn::new(0u16, 2u16, 69u16, 77u32);
        let on = [NoteOnEvent::new(3, id, 0.75)];
        let audio = unsafe { InputAudioBuffers::from_raw_buffers(&[], 256) };
        let mut outs = OutputAudioBuffers::empty();
        let mut result = EventBuffer::new();
        processor
            .process(
                &audio,
                &mut outs,
                &InputEvents::from_buffer(&on),
                &mut OutputEvents::from_buffer(&mut result),
                None,
                None,
            )
            .unwrap();
        assert_eq!(result.len(), 1);
        host::arm(&mut plugin, 0);
        if reset {
            processor.reset();
        }
        // A full host queue refuses the release. It must survive until the next callback.
        let mut full = Some(on[0]);
        let _ = processor.process(
            &audio,
            &mut outs,
            &InputEvents::empty(),
            &mut OutputEvents::from_buffer(&mut full),
            None,
            None,
        );
        host::arm(&mut plugin, 1);
        result.clear();
        processor
            .process(
                &audio,
                &mut outs,
                &InputEvents::empty(),
                &mut OutputEvents::from_buffer(&mut result),
                None,
                None,
            )
            .unwrap();
        assert!(
            matches!(result.iter().next().and_then(|e| e.as_core_event()), Some(CoreEventSpace::NoteOff(off)) if off.pckn()==id)
        );
        assert_eq!(result.len(), 1);
    }
}

#[test]
fn browser_metadata_preserves_identity_and_uses_wintoid() {
    let entry =
        unsafe { PluginEntry::load_from_raw(&voltmaster_note_fx::clap_entry, c"/test.clap") }
            .unwrap();
    let factory = entry.get_plugin_factory().unwrap();
    let descriptor = factory.plugin_descriptor(0).unwrap();
    assert_eq!(descriptor.id(), Some(c"org.voltmaster.note-fx"));
    assert_eq!(descriptor.name(), Some(c"Voltmaster"));
    assert_eq!(descriptor.vendor(), Some(c"wintoid"));
}
