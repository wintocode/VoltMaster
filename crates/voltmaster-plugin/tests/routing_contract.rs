use clack_extensions::{audio_ports::*, note_ports::*};
use clack_host::events::event_types::{MidiEvent, NoteOffEvent, NoteOnEvent};
use clack_host::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

// Count allocations only inside the process call on the current thread.
struct CountedSystem;
thread_local! { static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: CountedSystem = CountedSystem;
unsafe impl GlobalAlloc for CountedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|v| v.set(v.get().map(|n| n + 1)));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        ALLOCATIONS.with(|v| v.set(v.get().map(|n| n + 1)));
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn instance() -> PluginInstance<()> {
    // The entry is the static descriptor exported by our own linked plugin.
    let entry =
        unsafe { PluginEntry::load_from_raw(&voltmaster_plugin::clap_entry, c"/VoltMaster.clap") }
            .unwrap();
    let factory = entry.get_plugin_factory().unwrap();
    assert_eq!(factory.plugin_descriptors().count(), 1);
    let desc = factory.plugin_descriptor(0).unwrap();
    assert_eq!(desc.name(), Some(c"VoltMaster Routing Probe"));
    assert!(desc.features().any(|s| s == c"instrument"));
    let host = HostInfo::new("Routing Test", "VoltMaster", "", "1").unwrap();
    PluginInstance::new(
        |_| (),
        |_| (),
        &entry,
        c"org.voltmaster.routing-probe",
        &host,
    )
    .unwrap()
}

fn start(plugin: &mut PluginInstance<()>) -> StartedPluginAudioProcessor<()> {
    plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48_000.,
                min_frames_count: 1,
                max_frames_count: 8,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap()
}

fn render(
    processor: &mut StartedPluginAudioProcessor<()>,
    input: Option<f32>,
    events: InputEvents<'_>,
) -> [f32; 8] {
    let mut signal = [input.unwrap_or(0.); 8];
    let mut out = [f32::NAN; 8];
    let mut ins = AudioPorts::with_capacity(1, 1);
    let mut outs = AudioPorts::with_capacity(1, 1);
    let input_audio = ins.with_input_buffers(input.map(|_| AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_input_only(std::iter::once(InputChannel::variable(
            &mut signal,
        ))),
    }));
    let mut output_audio = outs.with_output_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_output_only(std::iter::once(out.as_mut_slice())),
    }]);
    let mut output_events = OutputEvents::void();
    ALLOCATIONS.with(|v| v.set(Some(0)));
    let result = processor.process(
        &input_audio,
        &mut output_audio,
        &events,
        &mut output_events,
        None,
        None,
    );
    let allocations = ALLOCATIONS.with(|v| v.replace(None));
    assert_eq!(allocations, Some(0));
    assert_eq!(result.unwrap(), ProcessStatus::Continue);
    out
}

#[test]
fn instrument_ports_and_event_offsets() {
    let mut plugin = instance();
    let handle = plugin.plugin_handle();
    let audio = handle.get_extension::<PluginAudioPorts>().unwrap();
    assert_eq!(
        (audio.count(&handle, true), audio.count(&handle, false)),
        (1, 1)
    );
    for input in [true, false] {
        let mut buf = AudioPortInfoBuffer::default();
        let info = audio.get(&handle, 0, input, &mut buf).unwrap();
        assert_eq!(
            info.name,
            if input {
                b"Oscillator Return".as_slice()
            } else {
                b"Pitch CV"
            }
        );
        assert_eq!(info.port_type, Some(AudioPortType::MONO));
        assert_eq!(info.channel_count, 1);
        assert_eq!(info.flags.contains(AudioPortFlags::IS_MAIN), !input);
        assert_eq!(info.in_place_pair, None);
    }
    let notes = handle.get_extension::<PluginNotePorts>().unwrap();
    assert_eq!(
        (notes.count(&handle, true), notes.count(&handle, false)),
        (1, 0)
    );
    let mut buf = NotePortInfoBuffer::default();
    let port = notes.get(&handle, 0, true, &mut buf).unwrap();
    assert_eq!(
        port.supported_dialects,
        NoteDialects::CLAP | NoteDialects::MIDI
    );
    assert_eq!(port.preferred_dialect, Some(NoteDialect::Clap));
    let q = 1.0 / 64.0;
    let expected = [0., 0., 0., q, q, q, q, q];
    let note = [NoteOnEvent::new(3, Pckn::from_raw(0, 0, 72, 1), 0.)];
    let midi = [MidiEvent::new(3, 0, [0x90, 72, 64])];
    for events in [
        InputEvents::from_buffer(&note),
        InputEvents::from_buffer(&midi),
    ] {
        let mut processor = start(&mut plugin);
        assert_eq!(render(&mut processor, Some(0.75), events), expected);
        plugin.deactivate(processor.stop_processing());
    }
}

#[test]
fn oscillator_return_never_reaches_cv() {
    let mut plugin = instance();
    let mut processor = start(&mut plugin);
    let key = Pckn::from_raw(0, 0, 72, 1);
    assert_eq!(
        render(&mut processor, Some(0.75), InputEvents::empty()),
        [0.; 8]
    );
    let release = [MidiEvent::new(0, 0, [0x90, 72, 0])];
    assert_eq!(
        render(
            &mut processor,
            Some(0.75),
            InputEvents::from_buffer(&release)
        ),
        [0.; 8]
    );
    let on = [NoteOnEvent::new(0, key, 1.)];
    let off = [NoteOffEvent::new(1, key, 0.)];
    assert_eq!(
        render(&mut processor, None, InputEvents::from_buffer(&on)),
        [1. / 64.; 8]
    );
    assert_eq!(
        render(&mut processor, Some(0.75), InputEvents::from_buffer(&off)),
        [1. / 64.; 8]
    );
    plugin.deactivate(processor.stop_processing());
}

#[test]
fn embedded_editor_lifecycle_contract() {
    use clack_extensions::gui::{GuiApiType, GuiConfiguration, PluginGui};
    let mut plugin = instance();
    let h = plugin.plugin_handle();
    let gui = h.get_extension::<PluginGui>().expect("Cocoa editor");
    let embedded = GuiConfiguration {
        api_type: GuiApiType::COCOA,
        is_floating: false,
    };
    assert!(gui.is_api_supported(&h, embedded));
    assert!(!gui.is_api_supported(
        &h,
        GuiConfiguration {
            is_floating: true,
            ..embedded
        }
    ));
    for _ in 0..10 {
        gui.create(&h, embedded).unwrap();
        assert!(gui.create(&h, embedded).is_err());
        let size = gui.get_size(&h).unwrap();
        assert!(size.width >= 300 && size.height >= 180);
        gui.destroy(&h);
        assert!(gui.get_size(&h).is_none());
    }
}
