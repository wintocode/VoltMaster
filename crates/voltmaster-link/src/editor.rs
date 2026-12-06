use super::{Endpoint, Role};
use crate::{
    musical::{Profile, Settings},
    views::Controls,
};
use baseview::HandlerError;
use clack_extensions::{
    audio_ports::*, audio_ports_config::*, gui::GuiSize, note_ports::*, state::PluginStateImpl,
};
use clack_plugin::{
    prelude::{ClapId, HostMainThreadHandle, PluginError},
    stream::{InputStream, OutputStream},
};
use std::{
    io::{Read, Write},
    sync::{Arc, atomic::Ordering::Relaxed},
};
use voltmaster_clap_ui::{EditorMain, EditorModel};

pub struct Model<'a, const LISTENER: bool>(pub Arc<Endpoint>, pub HostMainThreadHandle<'a>);
pub type BenchMain<'a, const LISTENER: bool> = EditorMain<Model<'a, LISTENER>>;
pub struct Readout {
    endpoint: Arc<Endpoint>,
    code: String,
    controls: Controls,
}
impl<const L: bool> EditorModel for Model<'_, L> {
    type View = Readout;
    const TITLE: &'static str = if L {
        "Voltmaster Listener"
    } else {
        "Voltmaster"
    };
    const SIZE: GuiSize = GuiSize {
        width: if L { 480 } else { 680 },
        height: if L { 240 } else { 550 },
    };
    fn view(&self) -> Readout {
        Readout {
            endpoint: self.0.clone(),
            code: String::new(),
            controls: Controls::default(),
        }
    }
    fn host_callback(&self) {
        use clack_extensions::state::HostState;
        if self
            .0
            .data
            .dirty
            .swap(false, std::sync::atomic::Ordering::AcqRel)
            && let Some(ext) = self.1.info().get_extension::<HostState>()
        {
            ext.mark_dirty(&self.1);
        }
    }
    fn note_port(&self, input: bool) -> Option<NotePortInfo<'static>> {
        (input || !L).then_some(NotePortInfo {
            id: ClapId::new(0),
            name: b"Notes",
            supported_dialects: if input && !L {
                NoteDialects::CLAP | NoteDialects::MIDI
            } else {
                NoteDialects::CLAP
            },
            preferred_dialect: Some(NoteDialect::Clap),
        })
    }
    fn audio_port(&self, input: bool) -> Option<AudioPortInfo<'static>> {
        let channels = self.0.data.channels.load(Relaxed);
        L.then_some(AudioPortInfo {
            id: ClapId::new(0),
            name: if input {
                b"Oscillator return"
            } else {
                b"Audio through"
            },
            flags: AudioPortFlags::IS_MAIN,
            channel_count: channels,
            port_type: Some(if channels == 1 {
                AudioPortType::MONO
            } else {
                AudioPortType::STEREO
            }),
            in_place_pair: Some(ClapId::new(0)),
        })
    }
}
impl PluginAudioPortsConfigImpl for Model<'_, true> {
    fn count(&self) -> u32 {
        2
    }
    fn get(&self, index: u32, writer: &mut AudioPortConfigWriter) {
        if index > 1 {
            return;
        }
        let channels = if index == 0 { 2 } else { 1 };
        let main = Some(MainPortInfo {
            channel_count: channels,
            port_type: Some(if channels == 1 {
                AudioPortType::MONO
            } else {
                AudioPortType::STEREO
            }),
        });
        writer.write(&AudioPortsConfiguration {
            id: ClapId::new(channels),
            name: if channels == 1 { b"Mono" } else { b"Stereo" },
            input_port_count: 1,
            output_port_count: 1,
            main_input: main,
            main_output: main,
        });
    }
    fn select(&self, id: ClapId) -> Result<(), PluginError> {
        if !(1..=2).contains(&id.get()) {
            return Err(PluginError::Message("Unknown audio layout"));
        }
        self.0.data.channels.store(id.get(), Relaxed);
        Ok(())
    }
}
impl<const L: bool> PluginStateImpl for Model<'_, L> {
    fn save(&self, out: &mut OutputStream) -> Result<(), PluginError> {
        if self.0.mode() == 3 {
            if L {
                out.write_all(b"VoltMaster-Listener-1\n")?;
            } else {
                let status = self.0.music().status();
                let pending = self.0.music().request.lock().unwrap();
                if let Some(profile) = status.profile.filter(|_| {
                    !status.running
                        && !matches!(
                            *pending,
                            Some(
                                crate::musical::Operation::Calibrate
                                    | crate::musical::Operation::Recalibrate
                                    | crate::musical::Operation::Retune
                                    | crate::musical::Operation::Cancel
                            )
                        )
                }) {
                    out.write_all(&profile.encode())?;
                } else {
                    let (lo, hi, step) = status.settings.grid.parts();
                    writeln!(
                        out,
                        "VoltMaster-Note-Setup-1 {lo} {hi} {step} {} {}",
                        status.settings.tolerance, status.settings.passes
                    )?;
                }
            }
            return Ok(());
        }
        out.write_all(b"VMRT")?;
        out.write_all(&[self.0.mode()])?;
        Ok(())
    }
    fn load(&self, input: &mut InputStream) -> Result<(), PluginError> {
        let mut bytes = Vec::new();
        input.take(32769).read_to_end(&mut bytes)?;
        if bytes.len() == 5 && &bytes[..4] == b"VMB1" && bytes[4] <= 2 {
            self.0.set_mode(3);
            if !L {
                self.0.music().restore(None);
            }
            return Ok(());
        }
        if bytes.len() == 5 && &bytes[..4] == b"VMRT" && bytes[4] <= 2 {
            self.0.set_mode(bytes[4]);
            return Ok(());
        }
        if L && bytes == b"VoltMaster-Listener-1\n" {
            self.0.set_mode(3);
            return Ok(());
        }
        if !L {
            if let Ok(profile) = Profile::decode(&bytes) {
                self.0.set_mode(3);
                self.0.load_profile(profile);
                return Ok(());
            }
            if let Ok(s) = std::str::from_utf8(&bytes)
                && let Some(body) = s.strip_prefix("VoltMaster-Note-Setup-1 ")
            {
                let f: Vec<_> = body.split_ascii_whitespace().collect();
                if let [l, h, g, t, p] = f[..]
                    && let (Ok(l), Ok(h), Ok(g), Ok(t), Ok(p)) =
                        (l.parse(), h.parse(), g.parse(), t.parse(), p.parse())
                    && let Ok(grid) = voltmaster_core::calibration::CalibrationGrid::new(l, h, g)
                    && let Ok(settings) = Settings::new(grid, t, p)
                {
                    self.0.set_mode(3);
                    self.0.music().restore(None);
                    self.0.change_settings(settings);
                    return Ok(());
                }
            }
        }
        Err(PluginError::Message("Invalid VoltMaster note state"))
    }
}
impl egui_baseview::App for Readout {
    fn build(
        &mut self,
        ctx: egui::Context,
        _: &mut egui_baseview::Frame,
    ) -> Result<(), HandlerError> {
        voltmaster_clap_ui::system_fonts(&ctx)
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut egui_baseview::Frame) {
        let e = &self.endpoint;
        let v = e.view();
        egui::CentralPanel::default().show(ui, |ui| {
            if e.mode() == 3 {
                self.controls.show(ui, e, &v, &mut self.code);
                return;
            }
            ui.heading(if e.role() == Role::Main {
                "Note routing test"
            } else {
                "Return listener"
            });
            if e.mode() == 0 {
                if e.role() == Role::Listener {
                    if ui.button("Listen on this track").clicked() {
                        e.set_mode(2)
                    }
                } else {
                    ui.label("Uncalibrated");
                    if ui.button("Test held note with a 50-cent bend").clicked() {
                        e.set_mode(1)
                    }
                    if ui.button("Test reference notes").clicked() {
                        e.set_mode(2)
                    }
                }
            } else {
                if e.role() == Role::Main {
                    ui.label(format!("Link code  {:06}", v.code));
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Main link code");
                        ui.text_edit_singleline(&mut self.code);
                        if ui.button("Link this Listener").clicked()
                            && let Ok(c) = self.code.trim().parse()
                        {
                            e.confirm_listener(c);
                        }
                    });
                }
                ui.label(if v.peer.is_some() && v.manual {
                    "Manually linked monitor"
                } else if v.peer.is_some() {
                    "Linked"
                } else {
                    "Enter the Note FX link code on this track’s Listener"
                });
                let hz = if e.role() == Role::Main {
                    v.received_hz
                } else {
                    v.local_hz
                };
                ui.monospace(
                    hz.map(|f| format!("{f:.3} Hz"))
                        .unwrap_or_else(|| "Waiting for a steady return".into()),
                );
                ui.label(format!(
                    "Note-ons  {}     Pitch expressions  {}     Frames  {}",
                    e.data.notes.load(Relaxed),
                    e.data.tunings.load(Relaxed),
                    e.data.frames.load(Relaxed)
                ));
                if ui.button("Stop test").clicked() {
                    e.set_mode(0)
                }
            }
            ui.separator();
            if ui.button("Open calibration controls").clicked() {
                e.set_mode(3);
            }
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
        if ui.ctx().has_requested_repaint() {
            // The macOS waker can request an immediate frame during draw, before
            // baseview clears its display-link flag. Retain the request through
            // WindowContext so the click's follow-up frame survives that clear.
            frame.baseview_window().request_redraw();
        }
    }
}
