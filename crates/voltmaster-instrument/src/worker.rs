use crate::transport::{CaptureQueue, Mode, Publication};
use clack_plugin::prelude::HostSharedHandle;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{
        AtomicBool, AtomicI32, AtomicU32, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use voltmaster_core::{
    Acquisition, AcquisitionFailure, AcquisitionStatus, Measurement, PitchIssue, calibration::*,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub low: u8,
    pub high: u8,
    pub step: u8,
    pub tolerance: f64,
    pub passes: u16,
    pub bounds: Option<OutputBounds>,
    pub settle_ms: u16,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            low: 36,
            high: 96,
            step: 12,
            tolerance: 2.,
            passes: 8,
            bounds: None,
            settle_ms: 100,
        }
    }
}
impl Settings {
    pub(crate) fn validate(self) -> Result<CalibrationSettings, String> {
        let grid = CalibrationGrid::new(self.low, self.high, self.step)
            .map_err(|_| "Choose two different notes separated by a whole number of steps.")?;
        CalibrationSettings::new(
            grid,
            self.bounds.unwrap_or(OutputBounds::new(-1., 1.).unwrap()),
            self.tolerance,
            self.passes,
        )
        .map_err(|_| "Tolerance and the pass limit must both be positive.".into())
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pass: u16,
    pub key: u8,
    pub output: f32,
    pub centre: f64,
    pub low: f64,
    pub high: f64,
    pub observations: u32,
    pub first_frame: u64,
    pub end_frame: u64,
    pub error: Option<f64>,
    pub in_tolerance: bool,
    pub issue: Option<String>,
}
impl Row {
    /// Lowest and highest observed pitch relative to this note's target, in cents.
    pub fn observed_cents(&self) -> Option<(f64, f64)> {
        self.error?;
        let target = 440. * 2_f64.powf((f64::from(self.key) - 69.) / 12.);
        Some((
            1200. * (self.low / target).log2(),
            1200. * (self.high / target).log2(),
        ))
    }
}
impl From<&PointResult> for Row {
    fn from(p: &PointResult) -> Self {
        let m = match p.evidence {
            Ok(m) | Err(AcquisitionFailure::Unstable(m)) => Some(m),
            _ => None,
        };
        Self {
            pass: p.trial.pass,
            key: p.trial.key,
            output: p.trial.output.get(),
            centre: m.map_or(0., |m| m.centre.get()),
            low: m.map_or(0., |m| m.low.get()),
            high: m.map_or(0., |m| m.high.get()),
            observations: m.map_or(0, |m| m.observations as u32),
            first_frame: m.map_or(0, |m| m.first_frame),
            end_frame: m.map_or(0, |m| m.end_frame),
            error: p.centre_error.map(Cents::get),
            in_tolerance: p.in_tolerance,
            issue: p.evidence.err().map(measurement_reason),
        }
    }
}
fn measurement_reason(issue: AcquisitionFailure) -> String {
    match issue {
        AcquisitionFailure::Timeout => "No measurement before the deadline.".into(),
        AcquisitionFailure::InvalidInterval => "Incomplete return capture.".into(),
        AcquisitionFailure::Unstable(m) => {
            format!("Pitch varied by {:.2} cents.", m.spread_cents())
        }
        AcquisitionFailure::Signal(PitchIssue::NoSignal) => {
            "No oscillator signal on the return.".into()
        }
        AcquisitionFailure::Signal(PitchIssue::Clipped) => {
            "The oscillator return is clipped.".into()
        }
        AcquisitionFailure::Signal(PitchIssue::Ambiguous) => {
            "The return has an ambiguous pitch.".into()
        }
        AcquisitionFailure::Signal(other) => format!("Unusable oscillator return ({other:?})."),
    }
}
pub(crate) fn status(report: &CalibrationReport) -> String {
    match report.outcome {
        RunOutcome::Running => "Calibrating".into(),
        RunOutcome::Succeeded => format!(
            "Calibrated · worst measured error {:.2} cents",
            report.verified_worst_error().unwrap().get()
        ),
        RunOutcome::Failed(reason) => match reason {
            CalibrationFailure::Cancelled => "Cancelled · uncalibrated".into(),
            CalibrationFailure::Interrupted => "Processing interrupted · uncalibrated".into(),
            CalibrationFailure::PassLimit => {
                "Pass limit reached before every note was in tune.".into()
            }
            CalibrationFailure::NoProgress => "The remaining error could not be corrected.".into(),
            CalibrationFailure::UnsupportedResponse => {
                "The return did not establish a rising pitch response.".into()
            }
            CalibrationFailure::Unreachable { key, limit } => format!(
                "MIDI {key} is outside tolerance at the output limit {:+.5}.",
                limit.get()
            ),
            CalibrationFailure::Measurement(e) => measurement_reason(e),
        },
    }
}
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub settings: Settings,
    pub running: bool,
    pub calibrated: bool,
    pub status: String,
    pub trial: Option<(u16, u8)>,
    pub rows: Vec<Row>,
    pub peak: f32,
    pub output: f32,
    pub current_note: Option<u8>,
    pub rate: u32,
    pub measured_grid: Option<CalibrationGrid>,
    pub report_tolerance: f64,
}
pub(crate) struct Model {
    pub settings: Settings,
    pub engine: Calibration,
    pub restored_rows: Vec<Row>,
    pub message: String,
    pub restored_tolerance: f64,
    pub restored_grid: Option<CalibrationGrid>,
    next_token: u64,
    token: u64,
    pub pending: Option<(u64, TrialId)>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            engine: Calibration::default(),
            restored_rows: Vec::new(),
            message: "Uncalibrated".into(),
            restored_tolerance: 2.,
            restored_grid: None,
            next_token: 0,
            token: 0,
            pending: None,
        }
    }
}
impl Model {
    pub(crate) fn report_tolerance(&self) -> f64 {
        if let Some(report) = self.engine.report() {
            report.settings.tolerance().get()
        } else if self.restored_rows.is_empty() {
            self.settings.tolerance
        } else {
            self.restored_tolerance
        }
    }
}
#[derive(Default)]
pub struct Controller {
    host: Mutex<Option<HostSharedHandle<'static>>>,
    pub(crate) model: Mutex<Model>,
    pub(crate) audio: Publication,
    pub(crate) live: AtomicU64,
    interrupted: AtomicBool,
    pub(crate) rate: AtomicU32,
    pub(crate) peak: AtomicU32,
    pub(crate) output: AtomicU32,
    pub(crate) key: AtomicI32,
    pub(crate) dirty: AtomicBool,
}
impl Controller {
    pub(crate) fn connect_host(&self, host: HostSharedHandle<'_>) {
        // Shared::drop revokes this handle under the same mutex before the CLAP host dies.
        // Editor callbacks and the joined worker can only use it while holding that guard.
        *self.host.lock().unwrap() = Some(unsafe { host.with_arbitrary_lifetime() });
    }
    pub(crate) fn disconnect_host(&self) {
        *self.host.lock().unwrap() = None;
    }
    pub(crate) fn lock(&self) -> MutexGuard<'_, Model> {
        self.model.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn settle_interruption(&self, m: &mut Model) {
        if m.pending.is_some() && self.live.load(Acquire) != m.token {
            m.engine.interrupt();
            m.pending = None;
            self.audio.publish(Mode::Idle);
            self.changed();
        }
    }
    pub(crate) fn changed(&self) {
        if !self.dirty.swap(true, AcqRel)
            && let Some(host) = self.host.lock().unwrap().as_ref()
        {
            host.request_callback();
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        let report = m.engine.report();
        let key = self.key.load(Relaxed) - 1;
        Snapshot {
            settings: m.settings,
            running: m.engine.action().is_some(),
            calibrated: m.engine.active_table().is_some(),
            trial: m.engine.action().map(|t| (t.pass, t.key)),
            status: report.map(status).unwrap_or_else(|| m.message.clone()),
            rows: report
                .map(|r| r.trials.iter().map(Row::from).collect())
                .unwrap_or_else(|| m.restored_rows.clone()),
            peak: f32::from_bits(self.peak.load(Relaxed)),
            output: f32::from_bits(self.output.load(Relaxed)),
            current_note: u8::try_from(key).ok(),
            rate: self.rate.load(Acquire),
            measured_grid: m.engine.active_table().map(CalibrationTable::grid),
            report_tolerance: m.report_tolerance(),
        }
    }
    pub fn configure(&self, settings: Settings) -> Result<(), String> {
        settings.validate()?;
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        if m.engine.action().is_some() {
            return Err("Cancel the current run before editing its settings.".into());
        }
        if m.settings == settings {
            return Ok(());
        }
        if let Some(table) = m.engine.active_table() {
            let fits = settings.bounds.is_some_and(|b| {
                let (lo, hi) = b.limits();
                table.outputs().iter().all(|v| (lo..=hi).contains(&v.get()))
            });
            if !fits {
                m.engine = Calibration::default();
                m.restored_rows.clear();
                m.message = "New route limits · uncalibrated".into();
                self.audio.publish(Mode::Idle);
            }
        }
        m.settings = settings;
        self.changed();
        Ok(())
    }
    pub fn start(&self, mode: CalibrationMode) -> Result<(), String> {
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        if m.engine.action().is_some() {
            return Err("Calibration is already running.".into());
        }
        let rate = self.rate.load(Acquire);
        if !matches!(rate, 44100 | 48000 | 96000) {
            return Err(if rate == 0 {
                "Enable the host audio engine to calibrate."
            } else {
                "Calibration supports 44.1, 48 and 96 kHz."
            }
            .into());
        }
        let settings = m.settings;
        let (lo, hi) = settings
            .bounds
            .ok_or("Set the digital limits for the dedicated pitch output.")?
            .limits();
        let slope = 2. * f64::from(settings.high - settings.low) / (f64::from(hi) - f64::from(lo));
        let centre = f64::from(settings.low) + 0.5 * f64::from(settings.high - settings.low);
        let nominal = NominalScale::new(
            centre - 0.5 * (f64::from(lo) + f64::from(hi)) * slope,
            slope,
        )
        .map_err(|_| "Invalid initial scale.")?;
        m.engine
            .start(settings.validate()?, nominal, mode)
            .map_err(|_| "Recalibrate needs an active calibration.")?;
        m.restored_rows.clear();
        m.next_token = m.next_token.wrapping_add(1).max(1);
        m.token = m.next_token;
        self.live.store(m.token, Release);
        self.publish_result(&mut m);
        self.changed();
        if let Some(host) = self.host.lock().unwrap().as_ref() {
            host.request_process();
        }
        Ok(())
    }
    pub fn cancel(&self) {
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        if m.engine.action().is_some() {
            self.live.store(0, Release);
            m.engine.cancel();
            m.pending = None;
            self.audio.publish(Mode::Idle);
            self.changed();
        }
    }
    fn publish_result(&self, m: &mut Model) {
        if let Some(t) = m.engine.action() {
            let epoch = self.audio.publish(Mode::Trial {
                token: m.token,
                output: t.output.get(),
            });
            m.pending = Some((epoch, t.id));
        } else {
            m.pending = None;
            if self
                .live
                .compare_exchange(m.token, 0, AcqRel, Acquire)
                .is_err()
            {
                m.engine.interrupt_unpublished();
            }
            self.audio.publish(
                m.engine
                    .active_table()
                    .cloned()
                    .map_or(Mode::Idle, Mode::Play),
            );
            self.changed();
        }
    }
    fn context(&self, epoch: u64) -> Option<(TrialId, Settings)> {
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        m.pending
            .filter(|(v, _)| *v == epoch)
            .map(|(_, id)| (id, m.settings))
    }
    fn measured(&self, epoch: u64, id: TrialId, result: Result<Measurement, AcquisitionFailure>) {
        let mut m = self.lock();
        self.settle_interruption(&mut m);
        if m.pending != Some((epoch, id)) {
            return;
        }
        m.engine.observe(id, result);
        self.publish_result(&mut m);
    }
    pub(crate) fn interrupt_from_audio(&self) {
        if self.live.swap(0, AcqRel) != 0 {
            self.interrupted.store(true, Release);
        }
    }
}
pub(crate) struct Worker {
    pub queue: Arc<CaptureQueue>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Worker {
    pub fn spawn(control: Arc<Controller>, rate: u32) -> std::io::Result<Self> {
        let queue = Arc::new(CaptureQueue::new());
        let stop = Arc::new(AtomicBool::new(false));
        let (rx, halt) = (queue.clone(), stop.clone());
        let thread = thread::Builder::new()
            .name("VoltMaster pitch".into())
            .spawn(move || {
                let Ok(mut acquisition) = Acquisition::new(rate) else {
                    return;
                };
                let mut active = None;
                while !halt.load(Acquire) {
                    if control.interrupted.swap(false, AcqRel) {
                        let mut model = control.lock();
                        control.settle_interruption(&mut model);
                        if control.live.load(Acquire) == 0 {
                            active = None;
                        }
                    }
                    let Some(block) = rx.pop() else {
                        thread::park_timeout(Duration::from_millis(
                            if control.live.load(Acquire) == 0 {
                                10
                            } else {
                                1
                            },
                        ));
                        continue;
                    };
                    if block.version != control.audio.version() || control.live.load(Acquire) == 0 {
                        continue;
                    }
                    if active.is_none_or(|(epoch, cmd, _)| {
                        epoch != block.version || cmd != block.command
                    }) {
                        let Some((id, settings)) = control.context(block.version) else {
                            continue;
                        };
                        let skip = u64::from(block.transition_frames)
                            + u64::from(rate) * u64::from(settings.settle_ms) / 1000;
                        let deadline = block
                            .command
                            .saturating_add(skip)
                            .saturating_add(30 * u64::from(rate));
                        if let Err(e) =
                            acquisition.begin(block.command, skip, deadline, settings.tolerance)
                        {
                            control.measured(block.version, id, Err(e));
                            continue;
                        }
                        active = Some((block.version, block.command, id));
                    }
                    let id = active.unwrap().2;
                    match acquisition.push(block.first, &block.samples[..block.len]) {
                        AcquisitionStatus::Pending => {}
                        AcquisitionStatus::Failed(e) => {
                            control.measured(block.version, id, Err(e));
                            active = None;
                        }
                        AcquisitionStatus::Measured(m) => {
                            control.measured(block.version, id, Ok(m));
                            active = None;
                        }
                    }
                }
            })?;
        Ok(Self {
            queue,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn started() -> Arc<Controller> {
        let control = Arc::new(Controller::default());
        control.rate.store(48_000, Release);
        control
            .configure(Settings {
                bounds: Some(OutputBounds::new(-0.5, 0.5).unwrap()),
                ..Settings::default()
            })
            .unwrap();
        control.start(CalibrationMode::Calibrate).unwrap();
        control
    }

    #[test]
    fn stopping_before_the_first_capture_finishes_the_run_without_an_editor() {
        let control = started();
        let _worker = Worker::spawn(control.clone(), 48_000).unwrap();
        control.dirty.store(false, Release);
        control.interrupt_from_audio();
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if control.lock().engine.report().unwrap().outcome
                == RunOutcome::Failed(CalibrationFailure::Interrupted)
            {
                break;
            }
            assert!(Instant::now() < deadline, "worker left the run in progress");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(control.dirty.load(Acquire));
    }

    #[test]
    fn an_interruption_before_final_publication_preserves_the_measured_points() {
        let control = started();
        let mut model = control.lock();
        let trial = model.engine.action().unwrap();
        model
            .engine
            .observe(trial.id, Err(AcquisitionFailure::Timeout));
        control.interrupt_from_audio();
        control.publish_result(&mut model);
        let report = model.engine.report().expect("partial run report");
        assert_eq!(
            report.outcome,
            RunOutcome::Failed(CalibrationFailure::Interrupted)
        );
        assert_eq!(report.trials.len(), 1);
        assert_eq!(report.trials[0].trial.id, trial.id);
        assert!(model.engine.active_table().is_none());
    }
}
