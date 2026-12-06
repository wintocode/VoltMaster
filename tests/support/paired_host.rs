use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use std::ffi::CStr;

pub fn instance(entry: PluginEntry, id: &CStr) -> PluginInstance<()> {
    let f = entry.get_plugin_factory().unwrap();
    assert_eq!(f.plugin_descriptor(0).unwrap().id(), Some(id));
    let host = HostInfo::new("VoltMaster bench", "VoltMaster", "", "1").unwrap();
    PluginInstance::new(|_| (), |_| (), &entry, id, &host).unwrap()
}

pub fn arm(plugin: &mut PluginInstance<()>, mode: u8) {
    let handle = plugin.plugin_handle();
    handle
        .get_extension::<PluginState>()
        .unwrap()
        .load(&handle, &mut [b'V', b'M', b'R', b'T', mode].as_slice())
        .unwrap();
}

pub fn activate(plugin: &mut PluginInstance<()>) -> StartedPluginAudioProcessor<()> {
    plugin
        .activate(
            |_, _| (),
            PluginAudioConfiguration {
                sample_rate: 48000.0,
                min_frames_count: 1,
                max_frames_count: 1024,
            },
        )
        .unwrap()
        .start_processing()
        .unwrap()
}
