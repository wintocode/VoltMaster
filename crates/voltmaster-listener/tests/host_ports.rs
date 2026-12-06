#[path = "../../../tests/support/paired_host.rs"]
mod host;
use clack_extensions::{audio_ports::*, audio_ports_config::PluginAudioPortsConfig, note_ports::*};
use clack_host::prelude::*;

#[test]
fn listener_passes_right_only_and_opposite_polarity_audio() {
    let entry = unsafe {
        PluginEntry::load_from_raw(
            &voltmaster_listener::clap_entry,
            c"/VoltMaster Listener.clap",
        )
    }
    .unwrap();
    let mut plugin = host::instance(entry, c"org.voltmaster.listener");
    let h = plugin.plugin_handle();
    let ports = h.get_extension::<PluginAudioPorts>().unwrap();
    for input in [true, false] {
        let mut info = AudioPortInfoBuffer::default();
        assert_eq!(ports.count(&h, input), 1);
        assert_eq!(ports.get(&h, 0, input, &mut info).unwrap().channel_count, 2);
    }
    assert_eq!(
        h.get_extension::<PluginNotePorts>()
            .unwrap()
            .count(&h, true),
        1
    );
    host::arm(&mut plugin, 2);
    let mut processor = host::activate(&mut plugin);
    let mut ins = AudioPorts::with_capacity(2, 1);
    let mut outs = AudioPorts::with_capacity(2, 1);
    for left in [[0., 0., 0., 0.], [0.125, -0.5, 0.25, -0.125]] {
        let right = [-0.125, 0.5, -0.25, 0.125];
        let mut source = [left, right];
        let mut delivered = [[f32::NAN; 4]; 2];
        let input = ins.with_input_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(
                source
                    .iter_mut()
                    .map(|c| InputChannel::variable(c.as_mut_slice())),
            ),
        }]);
        let mut output = outs.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(
                delivered.iter_mut().map(|c| c.as_mut_slice()),
            ),
        }]);
        processor
            .process(
                &input,
                &mut output,
                &InputEvents::empty(),
                &mut OutputEvents::void(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(delivered, source);
    }
}

#[test]
fn listener_passes_one_mono_channel_in_its_advertised_layout() {
    let entry = unsafe {
        PluginEntry::load_from_raw(
            &voltmaster_listener::clap_entry,
            c"/VoltMaster Listener.clap",
        )
    }
    .unwrap();
    let mut plugin = host::instance(entry, c"org.voltmaster.listener");
    let handle = plugin.plugin_handle();
    handle
        .get_extension::<PluginAudioPortsConfig>()
        .unwrap()
        .select(&handle, ClapId::new(1))
        .unwrap();
    let ports = handle.get_extension::<PluginAudioPorts>().unwrap();
    for input in [true, false] {
        let mut info = AudioPortInfoBuffer::default();
        assert_eq!(
            ports
                .get(&handle, 0, input, &mut info)
                .unwrap()
                .channel_count,
            1
        );
    }
    let mut processor = host::activate(&mut plugin);
    let mut ins = AudioPorts::with_capacity(1, 1);
    let mut outs = AudioPorts::with_capacity(1, 1);
    let mut source = [0.25_f32, -0.5, 0.0, 0.75];
    let mut delivered = [f32::NAN; 4];
    let input = ins.with_input_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_input_only(
            [InputChannel::variable(&mut source)].into_iter(),
        ),
    }]);
    let mut output = outs.with_output_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_output_only([delivered.as_mut_slice()].into_iter()),
    }]);
    processor
        .process(
            &input,
            &mut output,
            &InputEvents::empty(),
            &mut OutputEvents::void(),
            None,
            None,
        )
        .unwrap();
    assert_eq!(delivered, source);
}

#[test]
fn browser_metadata_preserves_identity_and_uses_wintoid() {
    let entry =
        unsafe { PluginEntry::load_from_raw(&voltmaster_listener::clap_entry, c"/test.clap") }
            .unwrap();
    let factory = entry.get_plugin_factory().unwrap();
    let descriptor = factory.plugin_descriptor(0).unwrap();
    assert_eq!(descriptor.id(), Some(c"org.voltmaster.listener"));
    assert_eq!(descriptor.name(), Some(c"Voltmaster Listener"));
    assert_eq!(descriptor.vendor(), Some(c"wintoid"));
}
