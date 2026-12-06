//! Host-owned Cocoa embedding and mono port declarations shared by both devices.
use baseview::dpi::LogicalSize;
use clack_extensions::gui::{GuiApiType, GuiConfiguration, GuiSize, PluginGuiImpl, Window};
use clack_extensions::{audio_ports::*, note_ports::*, state::PluginStateImpl};
use clack_plugin::prelude::PluginError;
use clack_plugin::prelude::{ClapId, PluginMainThread, PluginShared};
use egui_baseview::{EguiWindow, EguiWindowSettings};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::cell::RefCell;
use std::sync::Arc;
/// Finite return peak for the instrument and probe meters. Ordered magnitude bits
/// avoid floating-point operations on subnormals without changing the host FP mode.
pub fn return_peak(samples: &[f32]) -> f32 {
    let bits = samples
        .iter()
        .map(|v| v.to_bits() & 0x7fff_ffff)
        .filter(|b| (f32::MIN_POSITIVE.to_bits()..f32::INFINITY.to_bits()).contains(b))
        .max()
        .unwrap_or(0);
    f32::from_bits(bits)
}

pub fn system_fonts(ctx: &egui::Context) -> Result<(), baseview::HandlerError> {
    // The macOS system fonts are loaded on the main thread and never redistributed.
    let mut fonts = egui::FontDefinitions::empty();
    for (family, name) in [
        (egui::FontFamily::Proportional, "Helvetica"),
        (egui::FontFamily::Monospace, "Menlo"),
    ] {
        let bytes = std::fs::read(format!("/System/Library/Fonts/{name}.ttc"))?;
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.insert(family, vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    Ok(())
}

enum Editor {
    Closed,
    Created,
    Attached {
        _window: baseview::Window,
        container: EditorContainer,
    },
}

// The host owns its parent. This view belongs to the plug-in and controls
// visibility of its embedded OpenGL child without hiding any host controls.
struct EditorContainer(Retained<NSView>);

impl Drop for EditorContainer {
    fn drop(&mut self) {
        self.0.removeFromSuperview();
    }
}

pub trait EditorModel {
    type View: egui_baseview::App;
    const TITLE: &'static str;
    const SIZE: GuiSize;
    fn view(&self) -> Self::View;
    fn host_callback(&self) {}
    fn audio_port(&self, input: bool) -> Option<AudioPortInfo<'static>> {
        Some(AudioPortInfo {
            id: ClapId::new(0),
            name: if input {
                b"Oscillator Return"
            } else {
                b"Pitch CV"
            },
            flags: if input {
                AudioPortFlags::empty()
            } else {
                AudioPortFlags::IS_MAIN
            },
            channel_count: 1,
            port_type: Some(AudioPortType::MONO),
            in_place_pair: None,
        })
    }
    fn note_port(&self, input: bool) -> Option<NotePortInfo<'static>> {
        input.then_some(NotePortInfo {
            id: ClapId::new(0),
            name: b"Notes",
            supported_dialects: NoteDialects::CLAP | NoteDialects::MIDI,
            preferred_dialect: Some(NoteDialect::Clap),
        })
    }
}

pub struct EditorMain<M> {
    pub model: M,
    editor: RefCell<Editor>,
}
impl<M> EditorMain<M> {
    pub fn new(model: M) -> Self {
        Self {
            model,
            editor: RefCell::new(Editor::Closed),
        }
    }
}
impl<'a, S: PluginShared<'a>, M: EditorModel + 'a> PluginMainThread<'a, S> for EditorMain<M> {
    fn on_main_thread(&self) {
        self.model.host_callback();
    }
}
impl<M: PluginStateImpl> PluginStateImpl for EditorMain<M> {
    fn save(&self, out: &mut clack_plugin::stream::OutputStream) -> Result<(), PluginError> {
        self.model.save(out)
    }
    fn load(&self, input: &mut clack_plugin::stream::InputStream) -> Result<(), PluginError> {
        self.model.load(input)
    }
}
const COCOA: GuiConfiguration<'static> = GuiConfiguration {
    api_type: GuiApiType::COCOA,
    is_floating: false,
};
impl<M: clack_extensions::audio_ports_config::PluginAudioPortsConfigImpl>
    clack_extensions::audio_ports_config::PluginAudioPortsConfigImpl for EditorMain<M>
{
    fn count(&self) -> u32 {
        self.model.count()
    }
    fn get(
        &self,
        index: u32,
        writer: &mut clack_extensions::audio_ports_config::AudioPortConfigWriter,
    ) {
        self.model.get(index, writer)
    }
    fn select(&self, id: ClapId) -> Result<(), PluginError> {
        self.model.select(id)
    }
}
const UNAVAILABLE: PluginError = PluginError::Message("editor operation unavailable");

impl<M: EditorModel> PluginGuiImpl for EditorMain<M> {
    fn is_api_supported(&self, config: GuiConfiguration) -> bool {
        config.api_type == GuiApiType::COCOA && !config.is_floating
    }
    fn get_preferred_api(&self) -> Option<GuiConfiguration<'_>> {
        Some(COCOA)
    }
    fn create(&self, config: GuiConfiguration) -> Result<(), PluginError> {
        let mut state = self.editor.borrow_mut();
        if !self.is_api_supported(config) || !matches!(*state, Editor::Closed) {
            return Err(UNAVAILABLE);
        }
        *state = Editor::Created;
        Ok(())
    }
    fn destroy(&self) {
        self.editor.replace(Editor::Closed);
    }
    fn get_size(&self) -> Option<GuiSize> {
        (!matches!(*self.editor.borrow(), Editor::Closed)).then_some(M::SIZE)
    }
    fn set_scale(&self, _: f64) -> Result<(), PluginError> {
        Err(UNAVAILABLE)
    }
    fn set_size(&self, size: GuiSize) -> Result<(), PluginError> {
        if self.get_size() == Some(size) {
            Ok(())
        } else {
            Err(UNAVAILABLE)
        }
    }
    fn set_parent(&self, parent: Window) -> Result<(), PluginError> {
        let mtm = MainThreadMarker::new().ok_or(UNAVAILABLE)?;
        let ptr = parent.as_cocoa_nsview().ok_or(UNAVAILABLE)?;
        // The host provides a valid Cocoa NSView for this main-thread call.
        let host_view = unsafe { ptr.cast::<NSView>().as_ref() }.ok_or(UNAVAILABLE)?;
        let mut state = self.editor.borrow_mut();
        match &*state {
            Editor::Closed => return Err(UNAVAILABLE),
            Editor::Attached { container, .. } => {
                host_view.addSubview(&container.0);
                return Ok(());
            }
            Editor::Created => {}
        }
        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(f64::from(M::SIZE.width), f64::from(M::SIZE.height)),
        );
        let container = EditorContainer(NSView::initWithFrame(NSView::alloc(mtm), frame));
        container.0.setHidden(true);
        host_view.addSubview(&container.0);
        // The retained container outlives the baseview window, including its teardown.
        let parent =
            unsafe { Window::from_cocoa_nsview(Retained::as_ptr(&container.0).cast_mut().cast()) };
        let settings = EguiWindowSettings::new()
            .with_title(M::TITLE)
            .with_size(LogicalSize::new(
                M::SIZE.width as f64,
                M::SIZE.height as f64,
            ))
            .with_resizable(false)
            .with_parent(&parent);
        let child = EguiWindow::create(settings, self.model.view())
            .map_err(|_| PluginError::Message("failed to create Cocoa editor"))?;
        *state = Editor::Attached {
            _window: child,
            container,
        };
        Ok(())
    }
    fn set_transient(&self, _: Window) -> Result<(), PluginError> {
        Err(UNAVAILABLE)
    }
    fn show(&self) -> Result<(), PluginError> {
        match &*self.editor.borrow() {
            Editor::Attached { container, .. } => {
                container.0.setHidden(false);
                Ok(())
            }
            _ => Err(UNAVAILABLE),
        }
    }
    fn hide(&self) -> Result<(), PluginError> {
        match &*self.editor.borrow() {
            Editor::Attached { container, .. } => {
                container.0.setHidden(true);
                Ok(())
            }
            _ => Err(UNAVAILABLE),
        }
    }
}
impl<M: EditorModel> PluginAudioPortsImpl for EditorMain<M> {
    fn count(&self, input: bool) -> u32 {
        u32::from(self.model.audio_port(input).is_some())
    }
    fn get(&self, index: u32, input: bool, writer: &mut AudioPortInfoWriter) {
        if index == 0
            && let Some(info) = self.model.audio_port(input)
        {
            writer.set(&info);
        }
    }
}

impl<M: EditorModel> PluginNotePortsImpl for EditorMain<M> {
    fn count(&self, input: bool) -> u32 {
        u32::from(self.model.note_port(input).is_some())
    }
    fn get(&self, index: u32, input: bool, writer: &mut NotePortInfoWriter) {
        if index == 0
            && let Some(info) = self.model.note_port(input)
        {
            writer.set(&info);
        }
    }
}
