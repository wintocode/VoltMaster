//! Host-supplied project location. Names are diagnostic only.
use super::Shared;
use clack_plugin::extensions::prelude::*;
use clack_plugin::plugin::Plugin;
use std::ffi::CStr;

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Position {
    pub project: String,
    /// A live project namespace independently established by the host adapter.
    /// Bitwig 6.1.10 supplies the same saved UUID for two open project copies.
    pub live_project: String,
    pub branch: String,
    pub index: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Relation {
    Downstream,
    Unknown,
    Incompatible,
}

pub fn relation(main: &Position, listener: &Position) -> Relation {
    if !main.live_project.is_empty()
        && !listener.live_project.is_empty()
        && main.live_project != listener.live_project
    {
        return Relation::Incompatible;
    }
    if !main.project.is_empty() && !listener.project.is_empty() && main.project != listener.project
    {
        return Relation::Incompatible;
    }
    if !main.branch.is_empty() && !listener.branch.is_empty() && main.branch != listener.branch {
        return Relation::Incompatible;
    }
    if main.project.is_empty()
        || listener.project.is_empty()
        || main.branch.is_empty()
        || listener.branch.is_empty()
    {
        return Relation::Unknown;
    }
    match (main.index, listener.index) {
        (Some(a), Some(b)) if a < b => Relation::Downstream,
        (Some(_), Some(_)) => Relation::Incompatible,
        _ => Relation::Unknown,
    }
}

// Mirrors clap/ext/draft/project-location.h v2. The locked clap-sys lacks this draft.
#[repr(C)]
struct Element {
    flags: u64,
    kind: u32,
    track_kind: u32,
    index: u32,
    id: [u8; 1024],
    name: [u8; 256],
    color: [u8; 4],
}
#[repr(C)]
struct Vtable {
    set: unsafe extern "C" fn(*const clap_plugin, *const Element, u32),
}

#[derive(Clone, Copy)]
pub struct ProjectLocation;
unsafe impl Extension for ProjectLocation {
    const IDENTIFIERS: &[&CStr] = &[c"clap.project-location/2"];
    type ExtensionSide = PluginExtensionSide;
    unsafe fn from_raw(_: RawExtension<Self::ExtensionSide>) -> Self {
        Self
    }
}
unsafe impl<P> ExtensionImplementation<P> for ProjectLocation
where
    for<'a> P: Plugin<Shared<'a> = Shared>,
{
    const IMPLEMENTATION: RawExtensionImplementation =
        RawExtensionImplementation::new(&Vtable { set: set::<P> });
}

fn bytes(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&v| v == 0).unwrap_or(field.len())]
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

unsafe extern "C" fn set<P>(plugin: *const clap_plugin, path: *const Element, count: u32)
where
    for<'a> P: Plugin<Shared<'a> = Shared>,
{
    // CLAP supplies count readable elements until this callback returns.
    unsafe {
        PluginWrapper::<P>::handle(plugin, |p| {
            let elements = if path.is_null() || count > 32 {
                &[]
            } else {
                std::slice::from_raw_parts(path, count as usize)
            };
            let mut position = Position::default();
            let mut trace = Vec::new();
            for element in elements {
                let name = String::from_utf8_lossy(bytes(&element.name));
                if !name.is_empty() {
                    trace.push(name.into_owned());
                }
            }
            if let [first, middle @ .., last] = elements
                && first.kind == 1
                && last.kind == 4
            {
                position.project = hex(bytes(&first.id));
                position.index = (last.flags & 1 != 0).then_some(last.index);
                if middle.iter().any(|e| e.kind == 3)
                    && middle
                        .iter()
                        .all(|e| matches!(e.kind, 2..=5) && !bytes(&e.id).is_empty())
                {
                    position.branch = middle
                        .iter()
                        .map(|e| format!("{}-{}", e.kind, hex(bytes(&e.id))))
                        .collect::<Vec<_>>()
                        .join("/");
                }
            }
            p.shared()
                .endpoint
                .set_location(position, trace.join(" / "));
            Ok(())
        });
    }
}
