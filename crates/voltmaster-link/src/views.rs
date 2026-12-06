use crate::{
    Endpoint, Role, View,
    musical::{HeldPoint, Operation, Profile, Settings, Status},
    summary::{CalibrationSummary, Severity},
};
use egui::{Color32, RichText, Stroke, Ui, pos2, vec2};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering::Acquire,
};
use voltmaster_core::calibration::CalibrationGrid;

pub struct Controls {
    name: String,
    folder: String,
    browse: bool,
    files: Vec<PathBuf>,
    notice: String,
    pass: Option<u16>,
}
impl Default for Controls {
    fn default() -> Self {
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Library/Application Support/VoltMaster/Profiles");
        Self {
            name: String::new(),
            folder: base.to_string_lossy().into(),
            browse: false,
            files: Vec::new(),
            notice: String::new(),
            pass: None,
        }
    }
}
fn note(k: u8) -> String {
    let names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{} ({k})",
        names[usize::from(k % 12)],
        i16::from(k / 12) - 1
    )
}
impl Controls {
    pub fn show(&mut self, ui: &mut Ui, e: &Endpoint, v: &View, _code: &mut String) {
        if e.role() == Role::Listener {
            ui.heading("Voltmaster Listener");
            ui.label(if v.peer.is_some() {
                "Connected to Voltmaster"
            } else {
                "Connect from Voltmaster on this track"
            });
            ui.label(format!("Listener {:06}", v.code));
            ui.separator();
            ui.label(return_level(v.peak));
            ui.monospace(
                v.local_hz
                    .map_or_else(|| "Waiting for pitch".into(), |hz| format!("{hz:.3} Hz")),
            );
            return;
        }
        let status = e.music().status();
        egui::ScrollArea::vertical()
            .id_salt("main-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading("Voltmaster");
                ui.strong(&status.message);
                let target = f64::from_bits(e.music().audio.target.load(Acquire));
                if target.is_finite() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!(
                            "Target {}  {:.3} Hz",
                            note(target.round().clamp(0., 127.) as u8),
                            440. * 2f64.powf((target - 69.) / 12.)
                        ));
                        if let Some(hz) = v.received_hz {
                            let cents =
                                (voltmaster_core::discovery::musical_pitch(hz) - target) * 100.;
                            ui.label(format!("Return {hz:.3} Hz  {cents:+.2} cents"));
                        }
                    });
                } else if status.profile.is_some() {
                    ui.label("Playback ready · waiting for a note");
                } else {
                    ui.label("Waiting for a note");
                }
                if let Some(profile) = &status.profile {
                    let (lo, hi, _) = profile.settings.grid.parts();
                    if target.is_finite() && (target < f64::from(lo) || target > f64::from(hi)) {
                        ui.colored_label(
                            Color32::from_rgb(246, 183, 83),
                            "Estimated pitch outside the calibrated range",
                        );
                    }
                }
                self.connection(ui, e, v);
                ui.separator();
                let mut settings = status.settings;
                ui.add_enabled_ui(!status.running, |ui| grid_controls(ui, &mut settings));
                if settings != status.settings {
                    e.change_settings(settings);
                }
                let linked = v.peer.is_some();
                ui.horizontal_wrapped(|ui| {
                    for (label, op, enabled) in [
                        ("Calibrate", Operation::Calibrate, linked && !status.running),
                        (
                            "Recalibrate",
                            Operation::Recalibrate,
                            linked && !status.running && status.profile.is_some(),
                        ),
                        (
                            "Quick Retune",
                            Operation::Retune,
                            linked && !status.running && status.profile.is_some(),
                        ),
                        ("Cancel", Operation::Cancel, status.running),
                    ] {
                        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                            e.run(op);
                            self.pass = None;
                        }
                    }
                });
                if !status.running {
                    if !linked {
                        ui.small("Connect a Listener to calibrate, retune or measure live pitch.");
                    } else if status.profile.is_none() {
                        ui.small("Calibrate first to enable Recalibrate and Quick Retune.");
                    }
                    report(ui, &status);
                }
                if !status.points.is_empty() || status.active_pass.is_some() {
                    ui.separator();
                    let latest = status
                        .active_pass
                        .or_else(|| status.points.last().map(|p| p.pass))
                        .unwrap();
                    let mut selected = self.pass.unwrap_or(latest).min(latest);
                    ui.horizontal(|ui| {
                        ui.label("Held-note measurements");
                        egui::ComboBox::from_id_salt("held-pass")
                            .selected_text(format!("Pass {selected}"))
                            .show_ui(ui, |ui| {
                                for n in 1..=latest {
                                    ui.selectable_value(&mut selected, n, format!("Pass {n}"));
                                }
                            });
                    });
                    self.pass = (selected != latest).then_some(selected);
                    let rows: Vec<_> = status
                        .points
                        .iter()
                        .filter(|p| p.pass == selected)
                        .collect();
                    // Saved full-range evidence keeps its original grid and tolerance.
                    let measured_settings = status
                        .profile
                        .as_ref()
                        .map_or(status.evidence_settings.unwrap_or(status.settings), |p| {
                            p.settings
                        });
                    graph(ui, &rows, measured_settings);
                    egui::ScrollArea::vertical()
                        .id_salt("measurement-rows")
                        .auto_shrink([false, true])
                        .max_height(120.)
                        .show(ui, |ui| {
                            measurement_table(ui, &rows, measured_settings);
                        });
                }
                if !status.running {
                    ui.separator();
                    self.profiles(ui, e, status.profile.as_ref());
                }
            });
    }
    fn connection(&mut self, ui: &mut Ui, e: &Endpoint, v: &View) {
        if v.peer.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Listener connected");
                ui.small(return_level(v.peak));
            });
        } else if v.listeners.is_empty() {
            ui.label("Add Voltmaster Listener after HW CV Instrument on this track.");
        } else if v.listeners.len() == 1 {
            ui.horizontal(|ui| {
                if ui.button("Connect Listener").clicked() {
                    e.connect_candidate(&v.listeners[0]);
                }
                ui.add(egui::Label::new(&v.listeners[0].location).truncate())
                    .on_hover_text(&v.listeners[0].location);
            });
        } else {
            ui.menu_button("Connect Listener", |ui| {
                ui.set_max_width(500.);
                for candidate in &v.listeners {
                    let label = format!(
                        "{} · {:06} · {}",
                        candidate.location,
                        candidate.code,
                        &candidate.id[..candidate.id.len().min(8)]
                    );
                    if ui.button(label).clicked() {
                        e.connect_candidate(candidate);
                        ui.close();
                    }
                }
            });
        }
    }
    fn refresh(&mut self) {
        self.files = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() || p.extension().is_some_and(|s| s == "vmnote"))
            .collect();
        self.files.sort();
    }
    fn profiles(&mut self, ui: &mut Ui, e: &Endpoint, profile: Option<&Profile>) {
        ui.collapsing("Named profiles", |ui| {
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.name);
                if ui
                    .add_enabled(
                        profile.is_some() && !self.name.trim().is_empty(),
                        egui::Button::new("Save profile"),
                    )
                    .clicked()
                {
                    let filename = self.name.trim();
                    if Path::new(filename)
                        .file_name()
                        .is_none_or(|n| n != filename)
                        || filename == "."
                        || filename == ".."
                    {
                        self.notice = "Enter a file name".into();
                    } else {
                        let file = Path::new(&self.folder)
                            .join(filename)
                            .with_extension("vmnote");
                        self.notice = match save(&file, profile.unwrap()) {
                            Ok(()) => format!("Saved {}", file.display()),
                            Err(e) => e.to_string(),
                        };
                        self.refresh();
                    }
                }
                if ui.button("Browse").clicked() {
                    self.browse = !self.browse;
                    self.refresh();
                }
            });
            if self.browse {
                ui.horizontal(|ui| {
                    ui.label("Folder");
                    ui.text_edit_singleline(&mut self.folder);
                    if ui.button("Open folder").clicked() {
                        self.refresh();
                    }
                });
                if ui.button("Parent folder").clicked()
                    && let Some(parent) = Path::new(&self.folder).parent()
                {
                    self.folder = parent.display().to_string();
                    self.refresh();
                }
                let mut selected = None;
                for path in &self.files {
                    if let Some(label) = path.file_name()
                        && ui.button(label.to_string_lossy().as_ref()).clicked()
                    {
                        selected = Some(path.clone());
                    }
                }
                if let Some(path) = selected {
                    if path.is_dir() {
                        self.folder = path.display().to_string();
                        self.refresh();
                    } else {
                        let result = (|| -> Result<Profile, String> {
                            let mut buf = Vec::new();
                            fs::File::open(&path)
                                .and_then(|f| f.take(32769).read_to_end(&mut buf))
                                .map_err(|e| e.to_string())?;
                            Profile::decode(&buf).map_err(str::to_owned)
                        })();
                        match result {
                            Ok(p) => {
                                e.load_profile(p);
                                self.name = path
                                    .file_stem()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into();
                                self.notice = format!("Loaded {}", self.name);
                            }
                            Err(s) => self.notice = s,
                        }
                    }
                }
            }
            if !self.notice.is_empty() {
                ui.label(&self.notice);
            }
        });
    }
}
fn metric(ui: &mut Ui, title: &str, value: String, severity: Option<Severity>) {
    ui.vertical(|ui| {
        ui.small(title);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(9., 9.), egui::Sense::hover());
            let colour = match severity {
                Some(Severity::Green) => Color32::from_rgb(63, 210, 179),
                Some(Severity::Orange) => Color32::from_rgb(246, 183, 83),
                Some(Severity::Red) => Color32::from_rgb(240, 85, 85),
                None => Color32::GRAY,
            };
            ui.painter().circle_filled(rect.center(), 4., colour);
            ui.label(value);
        });
    });
}
fn report(ui: &mut Ui, status: &Status) {
    let Some(r) = CalibrationSummary::from_status(status) else {
        if !status.points.is_empty() {
            ui.small("Summary unavailable · incomplete verification pass");
        }
        return;
    };
    ui.separator();
    ui.small(if r.reference.is_some() {
        "Historical full-range verification · before Quick Retune"
    } else if r.failed {
        "Verification failed · complete pass"
    } else {
        "Full-range verification"
    });
    ui.columns(3, |cols| {
        metric(
            &mut cols[0],
            "Tuning offset",
            if r.offset.abs() >= 100. {
                format!("{:+.2} semitones", r.offset / 100.)
            } else {
                format!("{:+.2} cents", r.offset)
            },
            Some(Severity::classify(r.offset, 5., 50.)),
        );
        metric(
            &mut cols[1],
            "Tracking irregularity",
            r.irregularity
                .map_or_else(|| "Needs 3 points".into(), |v| format!("{v:.2} cents")),
            r.irregularity.map(|v| Severity::classify(v, 2., 10.)),
        );
        metric(
            &mut cols[2],
            "Final accuracy",
            format!("{:.2} cents", r.accuracy),
            Some(Severity::classify(
                r.accuracy,
                r.settings.tolerance * 0.8,
                r.settings.tolerance,
            )),
        );
    });
    let (lo, hi, _) = r.settings.grid.parts();
    ui.small(format!(
        "Pass {} · {} to {} · ±{:.2} cents · offset at MIDI {:.1}",
        r.pass,
        note(lo),
        note(hi),
        r.settings.tolerance,
        r.midpoint
    ));
    if let Some(p) = r.reference {
        let (lo, hi) = p.extremes();
        ui.small(format!(
            "Quick Retune · freshly checked {} only · {lo:+.2} to {hi:+.2} cents",
            note(p.key)
        ));
    }
}

fn save(dest: &Path, profile: &Profile) -> io::Result<()> {
    let parent = dest.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".{}.tmp", crate::ipc::random_id()?));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let result = f
        .write_all(&profile.encode())
        .and_then(|()| f.sync_all())
        .and_then(|()| fs::rename(&tmp, dest));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
fn grid_controls(ui: &mut Ui, settings: &mut Settings) {
    let (mut lo, mut hi, mut step) = settings.grid.parts();
    ui.horizontal_wrapped(|ui| {
        ui.label("Low note");
        egui::ComboBox::from_id_salt("lo")
            .selected_text(note(lo))
            .show_ui(ui, |ui| {
                for k in 0..=127 - step {
                    ui.selectable_value(&mut lo, k, note(k));
                }
            });
        let max = (127 - lo) / step;
        let n = ((f64::from(hi.saturating_sub(lo)) / f64::from(step)).round() as u8).clamp(1, max);
        hi = lo + n * step;
        ui.label("High note");
        egui::ComboBox::from_id_salt("hi")
            .selected_text(note(hi))
            .show_ui(ui, |ui| {
                for i in 1..=max {
                    let k = lo + i * step;
                    ui.selectable_value(&mut hi, k, note(k));
                }
            });
        ui.label("Step");
        egui::ComboBox::from_id_salt("step")
            .selected_text(format!("{step} st"))
            .show_ui(ui, |ui| {
                for i in 1..=127 - lo {
                    ui.selectable_value(&mut step, i, format!("{i} st"));
                }
            });
        let n = ((f64::from(hi - lo) / f64::from(step)).round() as u8).clamp(1, (127 - lo) / step);
        hi = lo + n * step;
    });
    ui.horizontal(|ui| {
        ui.label("Tolerance");
        ui.add(
            egui::DragValue::new(&mut settings.tolerance)
                .speed(0.1)
                .range(0.1..=100.)
                .suffix(" cents"),
        );
        ui.label("Maximum passes");
        ui.add(egui::DragValue::new(&mut settings.passes).range(1..=128));
    });
    settings.grid = CalibrationGrid::new(lo, hi, step).unwrap();
}
fn measurement_cell(ui: &mut Ui, width: f32, text: RichText, align: egui::Align) {
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    ui.allocate_ui_with_layout(
        vec2(width, height),
        if align == egui::Align::Max {
            egui::Layout::right_to_left(egui::Align::Center)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        },
        |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(text).truncate());
        },
    );
}
fn measurement_table(ui: &mut Ui, rows: &[&HeldPoint], settings: Settings) -> egui::Response {
    let content_width = (ui.available_width() - 4. * ui.spacing().item_spacing.x).max(0.);
    let widths = [0.14, 0.14, 0.20, 0.14, 0.38].map(|fraction| fraction * content_width);
    egui::Grid::new("measurements")
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            for (index, (col, width)) in ["Note", "Command", "Return", "Error", "Observed range"]
                .into_iter()
                .zip(widths)
                .enumerate()
            {
                let align = if index == 0 {
                    egui::Align::Min
                } else {
                    egui::Align::Max
                };
                measurement_cell(ui, width, RichText::new(col).strong(), align);
            }
            ui.end_row();
            for p in rows {
                let (lo, hi) = p.extremes();
                let error =
                    (voltmaster_core::discovery::musical_pitch(p.centre) - f64::from(p.key)) * 100.;
                measurement_cell(ui, widths[0], RichText::new(note(p.key)), egui::Align::Min);
                measurement_cell(
                    ui,
                    widths[1],
                    RichText::new(format!("{:.3}", p.command)).monospace(),
                    egui::Align::Max,
                );
                measurement_cell(
                    ui,
                    widths[2],
                    RichText::new(format!("{:.3} Hz", p.centre)).monospace(),
                    egui::Align::Max,
                );
                measurement_cell(
                    ui,
                    widths[3],
                    RichText::new(format!("{error:+.2} ¢")).color(colour(p, settings)),
                    egui::Align::Max,
                );
                measurement_cell(
                    ui,
                    widths[4],
                    RichText::new(format!("{lo:+.2} … {hi:+.2} ¢")).monospace(),
                    egui::Align::Max,
                );
                ui.end_row();
            }
        })
        .response
}
fn colour(p: &HeldPoint, s: Settings) -> Color32 {
    if p.in_tolerance(s) {
        Color32::from_rgb(63, 210, 179)
    } else {
        Color32::from_rgb(246, 183, 83)
    }
}
fn return_level(peak: f32) -> String {
    if peak > 0. {
        format!("Oscillator return   {:.1} dBFS", 20. * peak.log10())
    } else {
        "Oscillator return   silent".into()
    }
}
fn graph(ui: &mut Ui, points: &[&HeldPoint], s: Settings) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 85.), egui::Sense::hover());
    let area = rect.shrink(6.);
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 3., Color32::from_gray(24));
    let scale = points.iter().fold(s.tolerance * 1.4, |m, p| {
        let (a, b) = p.extremes();
        m.max(a.abs()).max(b.abs())
    });
    let y = |v: f64| area.center().y - (v / scale) as f32 * area.height() / 2.;
    paint.rect_filled(
        egui::Rect::from_min_max(
            pos2(area.left(), y(s.tolerance)),
            pos2(area.right(), y(-s.tolerance)),
        ),
        0.,
        Color32::from_rgb(26, 62, 55),
    );
    let (lo, hi, _) = s.grid.parts();
    for p in points {
        let x =
            area.left() + area.width() * (f32::from(p.key) - f32::from(lo)) / f32::from(hi - lo);
        let (a, b) = p.extremes();
        let c = colour(p, s);
        paint.line_segment([pos2(x, y(a)), pos2(x, y(b))], Stroke::new(2., c));
        paint.circle_filled(
            pos2(
                x,
                y((voltmaster_core::discovery::musical_pitch(p.centre) - f64::from(p.key)) * 100.),
            ),
            3.,
            c,
        );
    }
    ui.label(
        RichText::new(format!(
            "Tolerance ±{:.1} cents · scale ±{scale:.1}",
            s.tolerance
        ))
        .weak(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_page_explains_missing_listener_and_keeps_playback_ready() {
        let dir = PathBuf::from(format!("/tmp/vm-ui-{}", std::process::id()));
        let e = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
        let ctx = egui::Context::default();
        voltmaster_clap_ui::system_fonts(&ctx).unwrap();
        let render = |view: &View| {
            let mut controls = Controls::default();
            let mut texts = Vec::new();
            for _ in 0..3 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            pos2(0., 0.),
                            vec2(680., 550.),
                        )),
                        ..Default::default()
                    },
                    |ui| controls.show(ui, &e, view, &mut String::new()),
                );
                for shape in &out.shapes {
                    if let egui::Shape::Text(_) = &shape.shape {
                        assert!(
                            shape.shape.visual_bounding_rect().right() <= 681.,
                            "text overflow: {:?}",
                            shape.shape.visual_bounding_rect()
                        );
                    }
                }
                texts = out
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        if let egui::Shape::Text(t) = &s.shape {
                            Some(t.galley.text().to_owned())
                        } else {
                            None
                        }
                    })
                    .collect();
                out.textures_delta.clear();
            }
            texts.join("\n")
        };
        let text = render(&View::default());
        assert!(
            text.contains("Add Voltmaster Listener after HW CV Instrument on this track."),
            "{text}"
        );
        assert!(!text.contains("Performance"));
        let v = View {
            listeners: vec![crate::ListenerCandidate {
                id: "abcdef0123456789".into(),
                version: 1,
                code: 123,
                location: "Very long project / Track / Listener".repeat(5),
            }],
            ..View::default()
        };
        assert!(render(&v).contains("Connect Listener"));
        let connected = View {
            peer: Some("listener".into()),
            ..View::default()
        };
        assert!(render(&connected).contains("Listener connected"));
        let settings = Settings::new(CalibrationGrid::new(36, 84, 3).unwrap(), 2., 8).unwrap();
        let points: Vec<_> = settings
            .grid
            .keys()
            .map(|key| {
                let hz = 440. * 2f64.powf((f64::from(key) - 69.) / 12.);
                HeldPoint {
                    key,
                    command: f64::from(key) - 12.,
                    pass: 1,
                    centre: hz,
                    low: hz,
                    high: hz,
                }
            })
            .collect();
        let curve = voltmaster_core::correction::CorrectionCurve::from_knots(
            settings.grid,
            &points
                .iter()
                .map(|p| voltmaster_core::correction::CommandPitch::new(p.command).unwrap())
                .collect::<Vec<_>>(),
            voltmaster_core::correction::CommandRange::MIDI,
        )
        .unwrap();
        let profile = Profile::new(settings, curve, &points).unwrap();
        e.music().restore(Some(profile.clone()));
        let text = render(&View::default());
        assert!(text.contains("Playback ready"));
        assert!(
            text.contains("Tuning offset")
                && text.contains("Tracking irregularity")
                && text.contains("Final accuracy"),
            "{text}"
        );
        assert!(text.contains("Full-range verification"));
        let reference = points[4];
        e.music()
            .restore(Some(profile.with_retune(reference).unwrap()));
        let text = render(&connected);
        assert!(
            text.contains("Historical full-range verification"),
            "{text}"
        );
        assert!(text.contains("freshly checked C3 (48) only"));
        {
            let mut status = e.data.music.status.lock().unwrap();
            status.running = true;
            status.active_pass = Some(2);
        }
        let text = render(&connected);
        assert!(text.contains("Pass 2"));
        assert!(!text.contains("Final accuracy"));
        {
            let mut status = e.data.music.status.lock().unwrap();
            status.running = false;
            status.profile = None;
            status.settings = settings;
            status.points = points;
            status.points[0].high *= 1.01;
        }
        assert!(render(&connected).contains("Verification failed"));
        e.data.music.status.lock().unwrap().points.pop();
        assert!(render(&connected).contains("Summary unavailable"));
        drop(e);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn actions_require_listener_and_listener_editor_is_read_only() {
        let dir = PathBuf::from(format!("/tmp/vm-ui-actions-{}", std::process::id()));
        let main = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
        let listener = Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
        fn click(e: &Endpoint, view: &View, label: &str) {
            let ctx = egui::Context::default();
            voltmaster_clap_ui::system_fonts(&ctx).unwrap();
            let mut controls = Controls::default();
            let mut position = None;
            for frame in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(680., 550.))),
                    ..Default::default()
                };
                if frame >= 3 {
                    let pos = position.unwrap();
                    input.events = vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: frame == 3,
                            modifiers: egui::Modifiers::default(),
                        },
                    ];
                }
                let mut out =
                    ctx.run_ui(input, |ui| controls.show(ui, e, view, &mut String::new()));
                if frame == 2 {
                    position = out.shapes.iter().find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(s.shape.visual_bounding_rect().center())
                        }
                        _ => None,
                    });
                    assert!(position.is_some(), "missing action {label}");
                }
                out.textures_delta.clear();
            }
        }
        click(&main, &View::default(), "Calibrate");
        assert!(main.data.music.request.lock().unwrap().is_none());
        let connected = View {
            peer: Some("listener".into()),
            ..View::default()
        };
        click(&main, &connected, "Quick Retune");
        assert!(main.data.music.request.lock().unwrap().is_none());
        click(&main, &connected, "Calibrate");
        assert_eq!(
            main.data.music.request.lock().unwrap().take(),
            Some(Operation::Calibrate)
        );
        main.data.music.status.lock().unwrap().running = true;
        click(&main, &connected, "Calibrate");
        assert!(main.data.music.request.lock().unwrap().is_none());
        click(&main, &connected, "Cancel");
        assert_eq!(
            main.data.music.request.lock().unwrap().take(),
            Some(Operation::Cancel)
        );
        let ctx = egui::Context::default();
        voltmaster_clap_ui::system_fonts(&ctx).unwrap();
        let mut controls = Controls::default();
        let v = View {
            senders: vec![123],
            local_hz: Some(440.),
            ..View::default()
        };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            controls.show(ui, &listener, &v, &mut String::new())
        });
        let text = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Connect from Voltmaster") && text.contains("440.000 Hz"));
        assert!(!text.contains("Link to") && !text.contains("Connect Listener"));
        out.textures_delta.clear();
        drop((main, listener));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn measurement_columns_fill_the_available_width() {
        let ctx = egui::Context::default();
        voltmaster_clap_ui::system_fonts(&ctx).unwrap();
        let settings = Settings::new(CalibrationGrid::new(36, 84, 3).unwrap(), 2., 8).unwrap();
        let point = HeldPoint {
            key: 51,
            command: 38.778,
            pass: 1,
            centre: 155.585,
            low: 155.559,
            high: 155.608,
        };
        for width in [640., 1000.] {
            let mut measured = None;
            let mut last_column_edge = None;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(width, 300.))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let available = ui.available_width();
                    let rect = measurement_table(ui, &[&point], settings).rect;
                    measured = Some((available, rect.width()));
                });
                last_column_edge = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Observed range" => {
                        Some(shape.shape.visual_bounding_rect().right())
                    }
                    _ => None,
                });
                output.textures_delta.clear();
            }
            let (available, actual) = measured.unwrap();
            assert!(
                (last_column_edge.unwrap() - available).abs() < 2.,
                "last column text must reach the right edge"
            );
            assert!(
                (actual - available).abs() < 2.,
                "table width {actual}, available {available}"
            );
        }
    }

    #[test]
    fn sharp_note_names_use_visible_ascii_characters() {
        assert_eq!(note(61), "C#4 (61)");
        assert_eq!(note(39), "D#2 (39)");
    }

    #[test]
    fn range_outside_tolerance_is_amber_even_when_centre_is_inside() {
        let settings = Settings::new(CalibrationGrid::new(36, 84, 3).unwrap(), 2., 8).unwrap();
        let hz =
            |key: u8, cents: f64| 440. * 2f64.powf((f64::from(key) + cents / 100. - 69.) / 12.);
        for (key, centre, low, high) in [(39, 1.70, 1.40, 2.04), (54, 1.88, 1.68, 2.08)] {
            let point = HeldPoint {
                key,
                command: f64::from(key) - 12.,
                pass: 3,
                centre: hz(key, centre),
                low: hz(key, low),
                high: hz(key, high),
            };
            assert!(!point.in_tolerance(settings));
            assert_eq!(colour(&point, settings), Color32::from_rgb(246, 183, 83));
        }
    }
}
