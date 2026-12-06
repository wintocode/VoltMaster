use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
};
use std::time::Duration;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct ProbeSnapshot {
    pub notes: u64,
    pub blocks: u64,
    pub cv: f32,
    pub peak: f32,
}

// Each display field is independent; the audio thread never waits for a reader.
#[derive(Default)]
pub(crate) struct ProbeTelemetry {
    notes: AtomicU64,
    blocks: AtomicU64,
    cv: AtomicU32,
    peak: AtomicU32,
}

impl ProbeTelemetry {
    pub(crate) fn publish(&self, data: ProbeSnapshot) {
        self.notes.store(data.notes, Relaxed);
        self.cv.store(data.cv.to_bits(), Relaxed);
        self.peak.store(data.peak.to_bits(), Relaxed);
        self.blocks.store(data.blocks, Relaxed);
    }
    pub(crate) fn snapshot(&self) -> ProbeSnapshot {
        ProbeSnapshot {
            notes: self.notes.load(Relaxed),
            blocks: self.blocks.load(Relaxed),
            cv: f32::from_bits(self.cv.load(Relaxed)),
            peak: f32::from_bits(self.peak.load(Relaxed)),
        }
    }
}

pub(crate) struct Diagnostics(Arc<ProbeTelemetry>);

impl egui_baseview::App for Diagnostics {
    fn build(
        &mut self,
        ctx: egui::Context,
        _: &mut egui_baseview::Frame,
    ) -> Result<(), baseview::HandlerError> {
        voltmaster_clap_ui::system_fonts(&ctx)
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut egui_baseview::Frame) {
        let reading = self.0.snapshot();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Routing probe");
            ui.label("MIDI 60 → zero     MIDI 72 → +1/64");
            ui.separator();
            egui::Grid::new("routing readings")
                .spacing([24.0, 8.0])
                .show(ui, |ui| {
                    for (label, value) in [
                        ("Commanded CV", format!("{:+.6}", reading.cv)),
                        ("Oscillator return peak", format!("{:.5}", reading.peak)),
                        ("Note-ons", reading.notes.to_string()),
                        ("Processed blocks", reading.blocks.to_string()),
                    ] {
                        ui.label(label);
                        ui.monospace(value);
                        ui.end_row();
                    }
                });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}

pub(crate) struct ProbeModel(pub Arc<ProbeTelemetry>);
impl voltmaster_clap_ui::EditorModel for ProbeModel {
    type View = Diagnostics;
    const TITLE: &'static str = "VoltMaster Routing Probe";
    const SIZE: clack_extensions::gui::GuiSize = clack_extensions::gui::GuiSize {
        width: 360,
        height: 200,
    };
    fn view(&self) -> Diagnostics {
        Diagnostics(self.0.clone())
    }
}
pub(crate) type MainThread = voltmaster_clap_ui::EditorMain<ProbeModel>;
