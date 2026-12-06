use clack_host::prelude::*;
use clack_plugin::extensions::wrapper::PluginWrapper;
use std::sync::Arc;
use voltmaster_instrument::{Controller, Instrument};

pub fn instance() -> (PluginInstance<()>, Arc<Controller>) {
    // The instance is constructed from exactly this instrument's statically linked factory.
    let entry = unsafe {
        PluginEntry::load_from_raw(&voltmaster_instrument::clap_entry, c"/VoltMaster.clap")
    }
    .unwrap();
    let factory = entry.get_plugin_factory().unwrap();
    let descriptor = factory.plugin_descriptor(0).unwrap();
    assert_eq!(descriptor.name(), Some(c"VoltMaster"));
    assert_eq!(descriptor.id(), Some(c"org.voltmaster.instrument"));
    let host = HostInfo::new("VoltMaster bench", "VoltMaster", "", "1").unwrap();
    let mut plugin =
        PluginInstance::new(|_| (), |_| (), &entry, c"org.voltmaster.instrument", &host).unwrap();
    let controller = unsafe {
        PluginWrapper::<Instrument>::handle(plugin.plugin_handle().as_raw_ptr(), |p| {
            Ok(p.shared().controller.clone())
        })
    }
    .unwrap();
    (plugin, controller)
}
