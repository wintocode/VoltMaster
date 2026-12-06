use crate::{Controller, Settings, Snapshot};
use clack_extensions::{gui::GuiSize, state::HostState};
use clack_plugin::prelude::HostMainThreadHandle;
use egui::{Color32, ComboBox, DragValue, RichText, Stroke, Vec2, pos2};
use std::{
    sync::{Arc, atomic::Ordering::AcqRel},
    time::Duration,
};
use voltmaster_clap_ui::EditorModel;
use voltmaster_core::calibration::{CalibrationMode, OutputBounds};

pub struct InstrumentModel<'a> {
    pub(crate) control: Arc<Controller>,
    pub(crate) host: HostMainThreadHandle<'a>,
}
impl EditorModel for InstrumentModel<'_> {
    type View = InstrumentView;
    const TITLE: &'static str = "VoltMaster";
    const SIZE: GuiSize = GuiSize {
        width: 700,
        height: 650,
    };
    fn view(&self) -> InstrumentView {
        InstrumentView::new(self.control.clone())
    }
    fn host_callback(&self) {
        if self.control.dirty.swap(false, AcqRel)
            && let Some(ext) = self.host.info().get_extension::<HostState>()
        {
            ext.mark_dirty(&self.host);
        }
    }
}
const GREEN: Color32 = Color32::from_rgb(100, 207, 174);
const GOLD: Color32 = Color32::from_rgb(238, 190, 111);
fn note(key: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!(
        "{}{} ({key})",
        NAMES[usize::from(key % 12)],
        i16::from(key / 12) - 1
    )
}
impl Settings {
    fn aligned_high(self, low: u8, step: u8) -> u8 {
        let max = (127 - low) / step;
        let count = ((f64::from(self.high.saturating_sub(low)) / f64::from(step)).round() as u8)
            .clamp(1, max);
        low + count * step
    }
    pub fn with_step(self, step: u8) -> Self {
        let step = step.clamp(1, 127 - self.low);
        Self {
            step,
            high: self.aligned_high(self.low, step),
            ..self
        }
    }
    pub fn with_low(self, low: u8) -> Self {
        let low = low.min(127 - self.step);
        Self {
            low,
            high: self.aligned_high(low, self.step),
            ..self
        }
    }
}
pub struct InstrumentView {
    control: Arc<Controller>,
    draft: (f32, f32),
    last_bounds: Option<OutputBounds>,
    selected_pass: Option<u16>,
    error: Option<String>,
}
impl InstrumentView {
    fn new(control: Arc<Controller>) -> Self {
        let bounds = control.snapshot().settings.bounds;
        Self {
            control,
            draft: bounds.map_or((0., 0.), OutputBounds::limits),
            last_bounds: bounds,
            selected_pass: None,
            error: None,
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let mut config = s.settings;
        ui.horizontal_wrapped(|ui| {
            ui.label("Low note");
            ComboBox::from_id_salt("low")
                .selected_text(note(config.low))
                .width(84.)
                .show_ui(ui, |ui| {
                    for k in 0..=127 - config.step {
                        if ui.selectable_label(config.low == k, note(k)).clicked() {
                            config = config.with_low(k);
                        }
                    }
                });
            ui.label("High note");
            ComboBox::from_id_salt("high")
                .selected_text(note(config.high))
                .width(84.)
                .show_ui(ui, |ui| {
                    for k in (config.low + config.step..=127).step_by(usize::from(config.step)) {
                        ui.selectable_value(&mut config.high, k, note(k));
                    }
                });
            ui.label("Step");
            ComboBox::from_id_salt("step")
                .selected_text(format!("{} st", config.step))
                .width(64.)
                .show_ui(ui, |ui| {
                    for gap in 1..=127 - config.low {
                        if ui
                            .selectable_label(config.step == gap, format!("{gap} st"))
                            .clicked()
                        {
                            config = config.with_step(gap);
                        }
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Tolerance");
            ui.add(
                DragValue::new(&mut config.tolerance)
                    .range(0.001..=1200.)
                    .speed(0.1)
                    .suffix(" cents"),
            );
            ui.label("Maximum passes");
            ui.add(DragValue::new(&mut config.passes).range(1..=u16::MAX));
        });
        egui::CollapsingHeader::new("Pitch output limits and return settling")
            .default_open(config.bounds.is_none())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Minimum");
                    ui.add(DragValue::new(&mut self.draft.0).range(-1.0..=0.).speed(0.001).fixed_decimals(4));
                    ui.label("Maximum");
                    ui.add(DragValue::new(&mut self.draft.1).range(0.0..=1.).speed(0.001).fixed_decimals(4));
                    let bounds = OutputBounds::new(self.draft.0, self.draft.1).ok();
                    if ui.add_enabled(bounds.is_some() && bounds != config.bounds, egui::Button::new("Apply limits")).clicked() {
                        config.bounds = bounds;
                    }
                    ui.label("Settle");
                    ui.add(DragValue::new(&mut config.settle_ms).range(0..=u16::MAX).suffix(" ms"))
                        .on_hover_text("Extra return settling after the first audio block carrying the new pitch CV.");
                });
                if config.bounds.is_none() {
                    ui.weak("Set the digital range for your dedicated pitch output to enable calibration.");
                }
            });
        if config != s.settings {
            self.error = self.control.configure(config).err();
        }
    }

    fn point_report(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let Some(last) = s.rows.last() else {
            self.selected_pass = None;
            return;
        };
        if self
            .selected_pass
            .is_some_and(|pass| !s.rows.iter().any(|row| row.pass == pass))
        {
            self.selected_pass = None;
        }
        ComboBox::from_label("Measurement pass")
            .selected_text(
                self.selected_pass
                    .map_or_else(|| format!("Latest ({})", last.pass), |p| p.to_string()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.selected_pass,
                    None,
                    format!("Latest ({})", last.pass),
                );
                for sweep in s.rows.chunk_by(|a, b| a.pass == b.pass) {
                    let pass = sweep[0].pass;
                    ui.selectable_value(&mut self.selected_pass, Some(pass), pass.to_string());
                }
            });
        let pass = self.selected_pass.unwrap_or(last.pass);
        let rows = s.rows.iter().filter(|r| r.pass == pass);
        egui::Grid::new("measurements")
            .striped(true)
            .spacing([18., 4.])
            .show(ui, |ui| {
                for heading in ["Note", "Pitch CV", "Return", "Error", "Observed range"] {
                    ui.strong(heading);
                }
                ui.end_row();
                for r in rows.clone() {
                    ui.label(note(r.key));
                    ui.monospace(format!("{:+.5}", r.output));
                    if let (Some(error), Some((low, high))) = (r.error, r.observed_cents()) {
                        ui.monospace(format!("{:.3} Hz", r.centre));
                        ui.colored_label(
                            if r.in_tolerance { GREEN } else { GOLD },
                            format!("{error:+.2} ¢"),
                        );
                        ui.monospace(format!("{low:+.2} to {high:+.2} ¢"))
                            .on_hover_text(format!(
                                "{:.3} to {:.3} Hz across {} observations",
                                r.low, r.high, r.observations
                            ));
                    } else {
                        for _ in 0..3 {
                            ui.label("—");
                        }
                    }
                    ui.end_row();
                }
            });
        for r in rows {
            if let Some(issue) = &r.issue {
                ui.colored_label(GOLD, format!("{} · {issue}", note(r.key)));
            }
        }
        if let Some(grid) = s.measured_grid {
            let (low, high, step) = grid.parts();
            if step > 1 {
                ui.weak(format!("Measured every {step} semitones from {} to {}. Notes between these points use interpolation.", note(low), note(high)));
            }
        }
    }
}
impl egui_baseview::App for InstrumentView {
    fn build(
        &mut self,
        ctx: egui::Context,
        _: &mut egui_baseview::Frame,
    ) -> Result<(), baseview::HandlerError> {
        voltmaster_clap_ui::system_fonts(&ctx)?;
        ctx.set_theme(egui::Theme::Dark);
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
        style.spacing.item_spacing = Vec2::new(8., 7.);
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(23, 28, 32);
        ctx.set_style_of(egui::Theme::Dark, style);
        Ok(())
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut egui_baseview::Frame) {
        let s = self.control.snapshot();
        if self.last_bounds != s.settings.bounds {
            self.last_bounds = s.settings.bounds;
            self.draft = s.settings.bounds.map_or((0., 0.), OutputBounds::limits);
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("VoltMaster");
                ui.label(RichText::new(&s.status).color(if s.calibrated { GREEN } else { GOLD }));
                ui.horizontal_wrapped(|ui| {
                    let peak = if s.peak > 0. {
                        format!("{:.1} dBFS", 20. * s.peak.log10())
                    } else {
                        "−∞ dBFS".into()
                    };
                    ui.label(format!("Return  {peak}"));
                    ui.separator();
                    ui.monospace(format!("Pitch CV  {:+.5}", s.output));
                    if let Some(key) = s.current_note {
                        ui.separator();
                        ui.label(note(key));
                    }
                    if s.rate > 0 {
                        ui.separator();
                        ui.label(format!("{} kHz", f64::from(s.rate) / 1000.));
                    }
                });
                ui.separator();
                ui.add_enabled_ui(!s.running, |ui| self.controls(ui, &s));
                ui.horizontal_wrapped(|ui| {
                    let ready = !s.running
                        && s.settings.bounds.is_some()
                        && matches!(s.rate, 44100 | 48000 | 96000);
                    if ui
                        .add_enabled(ready, egui::Button::new("Calibrate"))
                        .clicked()
                    {
                        self.error = self.control.start(CalibrationMode::Calibrate).err();
                    }
                    if ui
                        .add_enabled(ready && s.calibrated, egui::Button::new("Recalibrate"))
                        .clicked()
                    {
                        self.error = self.control.start(CalibrationMode::Recalibrate).err();
                    }
                    if ui
                        .add_enabled(s.running, egui::Button::new("Cancel"))
                        .clicked()
                    {
                        self.control.cancel();
                        self.error = None;
                    }
                    if let Some((pass, key)) = s.trial {
                        ui.label(format!(
                            "Pass {pass} of {} · measuring {}",
                            s.settings.passes,
                            note(key)
                        ));
                    }
                });
                if s.rate == 0 {
                    ui.weak("Enable Bitwig’s audio engine to calibrate.");
                } else if !matches!(s.rate, 44100 | 48000 | 96000) {
                    ui.weak("Choose 44.1, 48 or 96 kHz to calibrate.");
                }
                if let Some(error) = &self.error {
                    ui.colored_label(GOLD, error);
                }
                ui.separator();
                ui.strong("Measured pitch error");
                draw_graph(ui, &s);
                self.point_report(ui, &s);
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}
fn draw_graph(ui: &mut egui::Ui, s: &Snapshot) {
    let (response, p) =
        ui.allocate_painter(Vec2::new(ui.available_width(), 128.), egui::Sense::hover());
    let region = response.rect.shrink2(Vec2::new(8., 12.));
    let tol = s.report_tolerance;
    let scale = s
        .rows
        .iter()
        .filter_map(|r| r.error)
        .fold(tol.max(0.01) * 1.4, |n, x| n.max(x.abs() * 1.08));
    let low = s.rows.iter().map(|r| r.key).min().unwrap_or(s.settings.low);
    let high = s
        .rows
        .iter()
        .map(|r| r.key)
        .max()
        .unwrap_or(s.settings.high);
    let x = |key: u8| {
        region.left()
            + region.width() * f32::from(key.saturating_sub(low))
                / f32::from(high.saturating_sub(low).max(1))
    };
    let y = |c: f64| region.center().y - region.height() * 0.5 * (c / scale) as f32;
    p.rect_filled(response.rect, 4., Color32::from_rgb(15, 21, 24));
    p.rect_filled(
        egui::Rect::from_min_max(pos2(region.left(), y(tol)), pos2(region.right(), y(-tol))),
        0.,
        Color32::from_rgb(31, 61, 52),
    );
    p.line_segment(
        [pos2(region.left(), y(0.)), pos2(region.right(), y(0.))],
        Stroke::new(1., Color32::from_gray(90)),
    );
    let latest = s.rows.last().map_or(0, |r| r.pass);
    let mut previous = None;
    for r in &s.rows {
        let Some(e) = r.error else {
            previous = None;
            continue;
        };
        let pt = pos2(x(r.key), y(e));
        let color = if r.pass == latest {
            if r.in_tolerance { GREEN } else { GOLD }
        } else {
            Color32::from_gray(100)
        };
        if let Some((pass, last)) = previous
            && r.pass == pass
        {
            p.line_segment([last, pt], Stroke::new(1., color));
        }
        p.circle_filled(pt, if r.pass == latest { 3. } else { 2. }, color);
        previous = Some((r.pass, pt));
    }
    ui.horizontal(|ui| {
        ui.weak(format!("MIDI {low}–{high}"));
        ui.separator();
        ui.weak(format!(
            "Tolerance ±{tol} cents · vertical scale ±{scale:.1}"
        ));
    });
}
