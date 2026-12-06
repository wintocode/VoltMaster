//! Drives a sweep on one held carrier, then verifies fresh held returns.
use crate::{
    Data, ipc,
    measurement::{Arm, Reply, TrialKey},
    musical::*,
};
use std::{
    sync::atomic::Ordering::Acquire,
    time::{Duration, Instant},
};
use voltmaster_core::{
    AcquisitionFailure, Measurement,
    calibration::{MusicalPitch, RunOutcome},
    correction::{CommandRange, CorrectionCurve},
    discovery::{DiscoveryFailure, SweepObservation, SweepTrace, musical_pitch},
    note_solver::NoteVerification,
};

#[derive(Clone, Copy, Debug)]
pub struct Live {
    pub rate: u32,
    pub middle: u64,
    pub hz: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Link,
    Low,
    PrepareOpening,
    Opening,
    Ramp,
    Closing,
    WitnessOne,
    WitnessTwo,
    Verify,
}
struct Run {
    kind: Operation,
    settings: Settings,
    prior: Option<Profile>,
    stage: Stage,
    token: Option<String>,
    nonce: u128,
    sequence: u32,
    pending: Option<Arm>,
    serial: u64,
    limit: Instant,
    stage_since: Instant,
    point_since: Instant,
    capture_after: u64,
    interrupted: u64,
    last: f64,
    from: f64,
    to: f64,
    speed: f64,
    retried: bool,
    rate: u32,
    sweep: Option<SweepTrace>,
    first_stamp: Option<u64>,
    seed: Option<CorrectionCurve>,
    solver: Option<NoteVerification>,
    key: u8,
    pass: u16,
    command: f64,
    markers: [f64; 2],
    witness: [f64; 2],
    slope: f64,
}
#[derive(Default)]
pub struct Controller {
    run: Option<Run>,
}
impl Controller {
    pub fn tick(
        &mut self,
        data: &Data,
        peer: Option<&str>,
        sample: Option<Live>,
        reply: Option<Reply>,
    ) -> Option<Arm> {
        let music = &data.music;
        let _control = music.control.lock().unwrap();
        let request = music.request.lock().unwrap().take();
        if let Some(op) = request {
            match op {
                Operation::Recall => {
                    self.run = None;
                    music.audio.drive(false, 0., 0., 0.);
                }
                Operation::Cancel => {
                    if self.run.take().is_some() {
                        finish(music, None, "Cancelled".into());
                    }
                }
                _ => {
                    let mut status = music.status.lock().unwrap();
                    let prior = status.profile.take();
                    if op != Operation::Calibrate && prior.is_none() {
                        status.message = "Calibrate before retuning".into();
                        return None;
                    }
                    let Ok(id) = ipc::random_id()
                        .and_then(|s| u128::from_str_radix(&s, 16).map_err(std::io::Error::other))
                    else {
                        drop(status);
                        finish(
                            music,
                            None,
                            "Could not start a fresh calibration session".into(),
                        );
                        return None;
                    };
                    let settings = if op == Operation::Retune {
                        prior.as_ref().unwrap().settings
                    } else {
                        status.settings
                    };
                    music.audio.publish(None);
                    music.audio.drive(false, 0., 0., 0.);
                    status.points.clear();
                    status.evidence_settings = Some(settings);
                    status.active_pass = None;
                    status.running = true;
                    status.message = "Waiting for the Listener on this track".into();
                    let now = Instant::now();
                    self.run = Some(Run {
                        kind: op,
                        settings,
                        prior,
                        stage: Stage::Link,
                        token: None,
                        nonce: id,
                        sequence: 0,
                        pending: None,
                        serial: 0,
                        limit: now + Duration::from_secs(300),
                        stage_since: now,
                        point_since: now,
                        capture_after: 0,
                        interrupted: music.audio.interruption.load(Acquire),
                        last: 0.,
                        from: 0.,
                        to: 0.,
                        speed: 2.0,
                        retried: false,
                        rate: 0,
                        sweep: None,
                        first_stamp: None,
                        seed: None,
                        solver: None,
                        key: 0,
                        pass: 1,
                        command: 0.,
                        markers: [0.; 2],
                        witness: [0.; 2],
                        slope: 1.,
                    });
                }
            }
        }
        let r = self.run.as_mut()?;
        if r.stage == Stage::Link {
            r.token = peer.map(str::to_owned);
        }
        match r.advance(data, peer, sample, reply) {
            Ok(Some(profile)) => {
                let message = if r.kind == Operation::Retune {
                    "Quick Retune verified"
                } else {
                    "Calibrated"
                };
                finish(music, Some(profile), message.into());
                self.run = None;
                None
            }
            Err(reason) => {
                finish(music, None, reason);
                self.run = None;
                None
            }
            Ok(None) => r.pending,
        }
    }
}
fn finish(music: &Musician, profile: Option<Profile>, message: String) {
    let mut status = music.status.lock().unwrap();
    music.audio.drive(false, 0., 0., 0.);
    music.audio.publish(profile.as_ref().map(|p| &p.curve));
    status.profile = profile;
    status.running = false;
    status.active_pass = None;
    status.message = message;
}
impl Run {
    fn issue(&mut self, data: &Data, to: f64, seconds: f64, stage: Stage) {
        self.serial = data.music.audio.drive(true, self.last, to, seconds);
        self.last = to;
        self.stage = stage;
        self.stage_since = Instant::now();
        self.pending = None;
    }
    fn status(&self, data: &Data, s: impl Into<String>) {
        data.music.status.lock().unwrap().message = s.into();
    }
    fn hold(&mut self, data: &Data, to: f64, stage: Stage) {
        self.issue(data, to, 0., stage);
    }
    fn result(
        &mut self,
        data: &Data,
        reply: Option<Reply>,
        tolerance: f64,
    ) -> Result<Option<Measurement>, String> {
        if data.music.audio.finished.load(Acquire) != self.serial {
            return Ok(None);
        }
        if self.pending.is_none() {
            self.sequence += 1;
            self.pending = Some(Arm {
                key: TrialKey {
                    run: self.nonce,
                    sequence: self.sequence,
                },
                tolerance,
                identification: matches!(self.stage, Stage::WitnessOne | Stage::WitnessTwo),
            });
        }
        let Some(answer) = reply.filter(|r| Some(r.key) == self.pending.map(|a| a.key)) else {
            return Ok(None);
        };
        self.pending = None;
        if answer.rate != self.rate {
            return Err("Sample rate changed during calibration".into());
        }
        answer.result.map(Some).map_err(|e| match e {
            AcquisitionFailure::Unstable(m) => {
                if self.stage == Stage::Verify {
                    data.music.status.lock().unwrap().points.push(HeldPoint {
                        key: self.key,
                        command: self.command,
                        pass: self.pass,
                        centre: m.centre.get(),
                        low: m.low.get(),
                        high: m.high.get(),
                    });
                }
                format!(
                    "Pitch varied by {:.2} cents at MIDI {}",
                    m.spread_cents(),
                    self.key
                )
            }
            AcquisitionFailure::Signal(i) => format!("No reliable oscillator pitch ({i:?})"),
            _ => format!("Return measurement interrupted ({e:?})"),
        })
    }
    fn advance(
        &mut self,
        data: &Data,
        peer: Option<&str>,
        sample: Option<Live>,
        reply: Option<Reply>,
    ) -> Result<Option<Profile>, String> {
        let audio = &data.music.audio;
        if audio.interruption.load(Acquire) != self.interrupted {
            return Err("Audio processing was interrupted".into());
        }
        if self.token.is_some() && self.token.as_deref() != peer {
            return Err("Lost the linked Listener".into());
        }
        let verifying = matches!(
            self.stage,
            Stage::WitnessOne | Stage::WitnessTwo | Stage::Verify
        );
        if !verifying && Instant::now() >= self.limit {
            return Err("Calibration timed out".into());
        }
        if verifying && self.point_since.elapsed() > Duration::from_secs(30) {
            return Err(format!("Verification timed out at MIDI {}", self.key));
        }
        if !matches!(self.stage, Stage::Link | Stage::Ramp)
            && self.stage_since.elapsed() > Duration::from_secs(30)
        {
            return Err(format!("No fresh oscillator return at note {}", self.key));
        }
        if let (Some(trace), Some(s)) = (&mut self.sweep, sample)
            && s.rate == self.rate
            && s.hz > 0.
            && s.middle >= self.capture_after
        {
            trace.push(SweepObservation {
                middle: s.middle,
                hz: s.hz,
            });
            self.first_stamp.get_or_insert(s.middle);
        }
        match self.stage {
            Stage::Link => {
                if self.token.is_none() {
                    return Ok(None);
                }
                self.rate = audio.rate.load(Acquire);
                if self.rate == 0 && self.stage_since.elapsed() < Duration::from_secs(5) {
                    return Ok(None);
                }
                if !matches!(self.rate, 44100 | 48000 | 96000) {
                    return Err("Activate the track at 44.1, 48 or 96 kHz".into());
                }
                if self.kind != Operation::Calibrate
                    && let Some(profile) = self.prior.as_ref()
                    && profile.settings.grid == self.settings.grid
                {
                    let seed = profile.curve.clone();
                    self.begin_holds(data, seed)?;
                } else {
                    self.key = self.settings.grid.parts().0;
                    self.from = f64::from(self.key);
                    self.last = self.from;
                    self.hold(data, self.from, Stage::Low);
                    self.status(data, format!("Locating the low note ({})", self.key));
                }
            }
            Stage::Low => {
                if let Some(m) = self.result(data, reply, 30.)? {
                    let p = musical_pitch(m.centre.get());
                    let (lo, hi, _) = self.settings.grid.parts();
                    if p > f64::from(lo) + 0.05 {
                        let next = (self.from - (p - f64::from(lo) + 0.6).clamp(1., 12.)).max(0.);
                        if next >= self.from {
                            return Err(format!(
                                "Low note {lo} is below the oscillator’s measured range"
                            ));
                        }
                        let seconds = (self.from - next) / 4.;
                        self.from = next;
                        self.issue(data, next, seconds, Stage::Low);
                    } else {
                        self.to = (self.from + (f64::from(hi) - p + 2.).max(1.)).min(127.);
                        self.begin_sweep(data)?;
                    }
                }
            }
            Stage::PrepareOpening => {
                if let Some(m) = self.result(data, reply, 30.)? {
                    self.capture_after = m.end_frame;
                    let seconds = (self.to - self.from) / self.speed;
                    self.sweep = Some(
                        SweepTrace::new(
                            self.from,
                            self.to,
                            self.rate,
                            seconds * f64::from(self.rate),
                        )
                        .map_err(|_| "Invalid sweep interval")?,
                    );
                    self.stage = Stage::Opening;
                    self.stage_since = Instant::now();
                }
            }
            Stage::Opening => {
                if self.sweep.as_ref().is_some_and(|s| s.len() >= 5) {
                    self.issue(
                        data,
                        self.to,
                        (self.to - self.from) / self.speed,
                        Stage::Ramp,
                    );
                    self.status(
                        data,
                        format!("Sweeping upward from {:.1} to {:.1}", self.from, self.to),
                    );
                }
            }
            Stage::Ramp => {
                if audio.finished.load(Acquire) == self.serial {
                    self.stage = Stage::Closing;
                    self.stage_since = Instant::now();
                    self.first_stamp = sample.map(|s| s.middle);
                }
            }
            Stage::Closing => {
                let trailing = sample.zip(self.first_stamp).is_some_and(|(s, start)| {
                    s.middle.saturating_sub(start) > u64::from(self.rate)
                });
                if trailing {
                    let trace = self.sweep.take().unwrap();
                    match trace.fit_seed(self.settings.grid, CommandRange::MIDI) {
                        Ok(seed) => self.begin_holds(data, seed)?,
                        Err(DiscoveryFailure::Coverage { low, high }) => {
                            let (kl, kh, _) = self.settings.grid.parts();
                            let old = (self.from, self.to);
                            if low > f64::from(kl) + 0.15 {
                                self.from = (self.from - 12.).max(0.);
                            }
                            if high < f64::from(kh) - 0.15 {
                                self.to = (self.to + 12.).min(127.);
                            }
                            if old == (self.from, self.to) {
                                return Err(format!(
                                    "Oscillator covered MIDI {low:.1}–{high:.1} on the available commands"
                                ));
                            }
                            self.begin_sweep(data)?;
                        }
                        Err(DiscoveryFailure::Timing) if !self.retried => {
                            self.retried = true;
                            self.speed *= 0.5;
                            self.begin_sweep(data)?;
                        }
                        Err(reason) => {
                            return Err(format!(
                                "Could not identify a reliable rising sweep ({reason:?})"
                            ));
                        }
                    }
                }
            }
            Stage::WitnessOne | Stage::WitnessTwo => {
                if let Some(m) = self.result(data, reply, 20.)? {
                    if self.stage == Stage::WitnessOne {
                        self.witness[0] = musical_pitch(m.centre.get());
                        self.hold(data, self.markers[1], Stage::WitnessTwo);
                    } else {
                        self.witness[1] = musical_pitch(m.centre.get());
                        self.hold(data, self.command, Stage::Verify);
                    }
                }
            }
            Stage::Verify => {
                if let Some(m) = self.result(data, reply, self.settings.tolerance)? {
                    let centre = musical_pitch(m.centre.get());
                    for i in 0..2 {
                        let expected = (self.markers[i] - self.command) * self.slope;
                        let observed = self.witness[i] - centre;
                        if !expected.is_finite()
                            || expected.abs() < 0.25
                            || observed * expected <= 0.
                            || observed.abs() < 0.18
                            || (observed - expected).abs() > 0.07 + expected.abs() * 0.22
                        {
                            return Err(format!(
                                "The return did not follow this track’s test bends at MIDI {}",
                                self.key
                            ));
                        }
                    }
                    let point = HeldPoint {
                        key: self.key,
                        command: self.command,
                        pass: self.pass,
                        centre: m.centre.get(),
                        low: m.low.get(),
                        high: m.high.get(),
                    };
                    data.music.status.lock().unwrap().points.push(point);
                    if self.kind == Operation::Retune {
                        if point.in_tolerance(self.settings) {
                            return self
                                .prior
                                .as_ref()
                                .unwrap()
                                .with_retune(point)
                                .map(Some)
                                .map_err(str::to_owned);
                        }
                        self.pass += 1;
                        if self.pass > self.settings.passes {
                            return Err("Quick Retune reached the pass limit".into());
                        }
                        self.command -= (centre - f64::from(self.key)) / self.slope;
                        if !(0. ..=127.).contains(&self.command) {
                            return Err("Retune exceeds the available note commands".into());
                        }
                    } else {
                        let solver = self.solver.as_mut().unwrap();
                        let trial = solver.next_trial().unwrap();
                        solver.observe(trial.id, Ok(m));
                        match solver.outcome() {
                            RunOutcome::Succeeded => {
                                let curve = solver.verified_curve().unwrap();
                                let status = data.music.status.lock().unwrap();
                                let count = self.settings.grid.keys().count();
                                return Profile::new(
                                    self.settings,
                                    curve,
                                    &status.points[status.points.len() - count..],
                                )
                                .map(Some)
                                .map_err(str::to_owned);
                            }
                            RunOutcome::Failed(reason) => {
                                return Err(format!(
                                    "Verification stopped at MIDI {} ({reason:?})",
                                    self.key
                                ));
                            }
                            RunOutcome::Running => {}
                        }
                    }
                    self.next_hold(data);
                }
            }
        }
        Ok(None)
    }
    fn begin_sweep(&mut self, data: &Data) -> Result<(), String> {
        if self.to <= self.from {
            return Err("No rising command interval is available".into());
        }
        self.sweep = None;
        self.first_stamp = None;
        self.issue(
            data,
            self.from,
            (self.last - self.from).abs() / 6.,
            Stage::PrepareOpening,
        );
        self.status(data, "Listening to the opening pitch");
        Ok(())
    }
    fn begin_holds(&mut self, data: &Data, seed: CorrectionCurve) -> Result<(), String> {
        if self.kind == Operation::Retune {
            let (lo, hi, _) = self.settings.grid.parts();
            self.key = self
                .settings
                .grid
                .keys()
                .min_by_key(|&k| (i16::from(k) * 2 - i16::from(lo) - i16::from(hi)).abs())
                .unwrap();
            self.command = seed
                .command_for(MusicalPitch::new(f64::from(self.key)).unwrap())
                .get();
        } else {
            self.solver = Some(
                NoteVerification::new(
                    &seed,
                    CommandRange::MIDI,
                    self.settings.tolerance,
                    self.settings.passes,
                )
                .map_err(|_| "Invalid discovery seed")?,
            );
        }
        self.seed = Some(seed);
        self.next_hold(data);
        Ok(())
    }
    fn next_hold(&mut self, data: &Data) {
        self.point_since = Instant::now();
        if let Some(t) = self.solver.as_ref().and_then(NoteVerification::next_trial) {
            self.key = t.key;
            self.command = t.command.get();
            self.pass = t.pass;
        }
        let seed = self.seed.as_ref().unwrap();
        let (low, high, _) = seed.grid().parts();
        let a = (f64::from(self.key) - 0.5).max(f64::from(low));
        let b = (f64::from(self.key) + 0.5).min(f64::from(high));
        let at = |x| seed.command_for(MusicalPitch::new(x).unwrap()).get();
        self.slope = (b - a) / (at(b) - at(a));
        // Fresh session-specific amplitudes and order distinguish this trial from another oscillator.
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.nonce, self.sequence, self.key, self.pass).hash(&mut h);
        let bits = h.finish();
        // Choose excursions in sounding semitones. A shallow physical response
        // needs a larger command change to distinguish it from a stationary tone.
        let a = (0.55 + ((bits & 1023) as f64) / 1024.) / self.slope;
        let b = (0.55 + (((bits >> 10) & 1023) as f64) / 1024.) / self.slope;
        self.markers = if self.command < a {
            [self.command + a, self.command + a + b]
        } else if self.command + b > 127. {
            [self.command - a, self.command - a - b]
        } else {
            [self.command - a, self.command + b]
        };
        self.markers = self.markers.map(|v| v.clamp(0., 127.));
        if bits & (1 << 20) != 0 {
            self.markers.swap(0, 1);
        }
        {
            let mut status = data.music.status.lock().unwrap();
            status.active_pass = Some(self.pass);
            status.message = format!(
                "Verifying MIDI {} · pass {} of {}",
                self.key, self.pass, self.settings.passes
            );
        }
        self.hold(data, self.markers[0], Stage::WitnessOne);
    }
}

#[cfg(test)]
mod recall_tests {
    use super::*;
    use crate::{Endpoint, Role};
    use std::{sync::Arc, thread};
    use voltmaster_core::{calibration::CalibrationGrid, correction::CommandPitch};

    fn profile() -> Profile {
        let settings = Settings::new(CalibrationGrid::new(48, 72, 12).unwrap(), 2., 8).unwrap();
        let commands = [48., 60., 72.].map(|v| CommandPitch::new(v).unwrap());
        let curve =
            CorrectionCurve::from_knots(settings.grid, &commands, CommandRange::MIDI).unwrap();
        let points: Vec<_> = settings
            .grid
            .keys()
            .map(|key| {
                let hz = 440. * 2f64.powf((f64::from(key) - 69.) / 12.);
                HeldPoint {
                    key,
                    command: f64::from(key),
                    pass: 1,
                    centre: hz,
                    low: hz,
                    high: hz,
                }
            })
            .collect();
        Profile::new(settings, curve, &points).unwrap()
    }

    #[test]
    fn recall_racing_a_consumed_calibration_request_preserves_the_loaded_profile() {
        let dir = std::path::PathBuf::from(format!("/tmp/vm-recall-{}", ipc::random_id().unwrap()));
        let endpoint = Endpoint::in_directory(Role::Main, dir.clone()).unwrap();
        let data = Arc::clone(&endpoint.data);
        let recalled = profile();
        for _ in 0..64 {
            let status = data.music.status.lock().unwrap();
            *data.music.request.lock().unwrap() = Some(Operation::Calibrate);
            let worker_data = Arc::clone(&data);
            let worker = thread::spawn(move || {
                let mut controller = Controller::default();
                controller.tick(&worker_data, None, None, None);
                controller
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while data.music.request.lock().unwrap().is_some() {
                assert!(
                    Instant::now() < deadline,
                    "controller did not consume the request"
                );
                thread::yield_now();
            }
            // The tick has consumed Calibrate and is waiting for this status lock.
            // Restore must serialize with that whole tick, including its later writes.
            drop(status);
            data.music.restore(Some(recalled.clone()));
            let mut controller = worker.join().unwrap();
            controller.tick(&data, None, None, None);
            let status = data.music.status();
            assert!(!status.running, "recall left calibration running");
            assert_eq!(status.profile.as_ref(), Some(&recalled));
            assert_eq!(data.music.audio.corrected_pitch(60.), Some(60.));
            assert!(!data.music.audio.command().unwrap().gate);
        }
        drop(data);
        drop(endpoint);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
