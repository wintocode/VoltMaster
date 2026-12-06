//! Validated musical state and the lock-free handoff between the worker and host.
use std::sync::{
    Mutex,
    atomic::{
        AtomicBool, AtomicU32, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};
use voltmaster_core::{
    calibration::{CalibrationGrid, MusicalPitch},
    correction::*,
    discovery::musical_pitch,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub grid: CalibrationGrid,
    pub tolerance: f64,
    pub passes: u16,
}
impl Settings {
    pub fn new(grid: CalibrationGrid, tolerance: f64, passes: u16) -> Result<Self, &'static str> {
        if !tolerance.is_finite() || tolerance <= 0. || passes == 0 {
            return Err("Invalid tolerance or pass count");
        }
        Ok(Self {
            grid,
            tolerance,
            passes,
        })
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            grid: CalibrationGrid::new(36, 96, 12).unwrap(),
            tolerance: 2.,
            passes: 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldPoint {
    pub key: u8,
    pub command: f64,
    pub pass: u16,
    pub centre: f64,
    pub low: f64,
    pub high: f64,
}
impl HeldPoint {
    pub fn extremes(self) -> (f64, f64) {
        (
            (musical_pitch(self.low) - f64::from(self.key)) * 100.,
            (musical_pitch(self.high) - f64::from(self.key)) * 100.,
        )
    }
    pub fn in_tolerance(self, settings: Settings) -> bool {
        let (lo, hi) = self.extremes();
        self.pass > 0
            && self.pass <= settings.passes
            && self.low > 0.
            && self.low <= self.centre
            && self.centre <= self.high
            && lo.abs().max(hi.abs()) <= settings.tolerance + 1e-9
            && self.high.is_finite()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub settings: Settings,
    pub curve: CorrectionCurve,
    pub points: Vec<HeldPoint>,
    pub retune: Option<HeldPoint>,
}
impl Profile {
    pub fn new(
        settings: Settings,
        curve: CorrectionCurve,
        points: &[HeldPoint],
    ) -> Result<Self, &'static str> {
        if points.len() != settings.grid.keys().count() || settings.grid != curve.grid() {
            return Err("Incomplete verified grid");
        }
        if !points
            .iter()
            .zip(settings.grid.keys())
            .zip(curve.knots())
            .all(|((p, key), q)| {
                p.key == key
                    && p.pass == points[0].pass
                    && p.command == q.get()
                    && p.in_tolerance(settings)
            })
        {
            return Err("Invalid held-note evidence");
        }
        Ok(Self {
            settings,
            curve,
            points: points.to_vec(),
            retune: None,
        })
    }
    pub fn with_retune(&self, reference: HeldPoint) -> Result<Self, &'static str> {
        let old = self
            .points
            .iter()
            .find(|p| p.key == reference.key)
            .ok_or("Unknown reference")?;
        if !reference.in_tolerance(self.settings) {
            return Err("Retune reference outside tolerance");
        }
        let offset = reference.command - old.command;
        let commands: Result<Vec<_>, _> = self
            .points
            .iter()
            .map(|p| CommandPitch::new(p.command + offset))
            .collect();
        let curve = CorrectionCurve::from_knots(
            self.settings.grid,
            &commands.map_err(|_| "Retune outside the command range")?,
            CommandRange::MIDI,
        )
        .map_err(|_| "Invalid retune curve")?;
        Ok(Self {
            settings: self.settings,
            curve,
            points: self.points.clone(),
            retune: Some(reference),
        })
    }
    pub fn encode(&self) -> Vec<u8> {
        let (lo, hi, step) = self.settings.grid.parts();
        let mut body = format!(
            "VoltMaster-Note-Profile-1 semitones\n{lo} {hi} {step} {} {}\n",
            self.settings.tolerance, self.settings.passes
        );
        for (kind, p) in self
            .points
            .iter()
            .map(|p| ("held", p))
            .chain(self.retune.iter().map(|p| ("retune", p)))
        {
            use std::fmt::Write;
            writeln!(
                body,
                "{kind} {} {} {} {} {} {}",
                p.key, p.command, p.pass, p.centre, p.low, p.high
            )
            .unwrap();
        }
        body.into_bytes()
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > 32768 || !bytes.ends_with(b"\n") {
            return Err("Incomplete or oversized note profile");
        }
        let mut lines = std::str::from_utf8(bytes)
            .map_err(|_| "Invalid note profile")?
            .lines();
        if lines.next() != Some("VoltMaster-Note-Profile-1 semitones") {
            return Err("Unknown note profile");
        }
        let parts: Vec<_> = lines
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace()
            .collect();
        let [lo, hi, step, tol, passes] = parts[..] else {
            return Err("Invalid settings");
        };
        fn parse<T: std::str::FromStr>(v: &str) -> Result<T, &'static str> {
            v.parse().map_err(|_| "Invalid numeric field")
        }
        let grid = CalibrationGrid::new(parse(lo)?, parse(hi)?, parse(step)?)
            .map_err(|_| "Invalid note grid")?;
        let settings = Settings::new(grid, parse(tol)?, parse(passes)?)?;
        let mut points = Vec::new();
        let mut reference = None;
        for line in lines {
            let cols: Vec<_> = line.split_ascii_whitespace().collect();
            let [kind, key, q, pass, centre, low, high] = cols[..] else {
                return Err("Invalid evidence");
            };
            let p = HeldPoint {
                key: parse(key)?,
                command: parse(q)?,
                pass: parse(pass)?,
                centre: parse(centre)?,
                low: parse(low)?,
                high: parse(high)?,
            };
            match kind {
                "held" if reference.is_none() && points.len() < 128 => points.push(p),
                "retune" if reference.is_none() => reference = Some(p),
                _ => return Err("Unexpected evidence"),
            }
        }
        let commands: Result<Vec<_>, _> = points
            .iter()
            .map(|p| CommandPitch::new(p.command))
            .collect();
        let curve = CorrectionCurve::from_knots(
            grid,
            &commands.map_err(|_| "Invalid command")?,
            CommandRange::MIDI,
        )
        .map_err(|_| "Incomplete note grid")?;
        let profile = Self::new(settings, curve, &points)?;
        if let Some(p) = reference {
            profile.with_retune(p)
        } else {
            Ok(profile)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Calibrate,
    Recalibrate,
    Retune,
    Cancel,
    Recall,
}
#[derive(Clone, Debug)]
pub struct Status {
    pub settings: Settings,
    /// Settings that produced held evidence, independent of the next run controls.
    pub evidence_settings: Option<Settings>,
    pub message: String,
    pub running: bool,
    pub active_pass: Option<u16>,
    pub points: Vec<HeldPoint>,
    pub profile: Option<Profile>,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            evidence_settings: None,
            message: "Uncalibrated".into(),
            running: false,
            active_pass: None,
            points: Vec::new(),
            profile: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Drive {
    pub serial: u64,
    pub gate: bool,
    pub from: f64,
    pub to: f64,
    pub seconds: f64,
}
pub struct AudioControl {
    map_version: AtomicU64,
    active: AtomicBool,
    keys: [AtomicU64; 128],
    low_key: AtomicU32,
    high_key: AtomicU32,
    low_command: AtomicU64,
    high_command: AtomicU64,
    serial: AtomicU64,
    gate: AtomicBool,
    from: AtomicU64,
    to: AtomicU64,
    seconds: AtomicU64,
    pub started: AtomicU64,
    pub finished: AtomicU64,
    pub rate: AtomicU32,
    pub interruption: AtomicU64,
    pub target: AtomicU64,
    pub target_version: AtomicU64,
}
impl Default for AudioControl {
    fn default() -> Self {
        Self {
            map_version: 0.into(),
            active: false.into(),
            keys: std::array::from_fn(|_| 0.into()),
            low_key: 0.into(),
            high_key: 127.into(),
            low_command: 0f64.to_bits().into(),
            high_command: 127f64.to_bits().into(),
            serial: 0.into(),
            gate: false.into(),
            from: 0.into(),
            to: 0.into(),
            seconds: 0.into(),
            started: 0.into(),
            finished: 0.into(),
            rate: 0.into(),
            interruption: 0.into(),
            target: f64::NAN.to_bits().into(),
            target_version: 0.into(),
        }
    }
}
impl AudioControl {
    // Map and drive each have a single control-thread writer under the musician lock.
    pub fn publish(&self, curve: Option<&CorrectionCurve>) {
        self.set_target(None);
        self.map_version.fetch_add(1, AcqRel);
        if let Some(curve) = curve {
            let (low, high, _) = curve.grid().parts();
            self.low_key.store(u32::from(low), Relaxed);
            self.high_key.store(u32::from(high), Relaxed);
            let (low, high) = curve.limits().ends();
            self.low_command.store(low.to_bits(), Relaxed);
            self.high_command.store(high.to_bits(), Relaxed);
            for (key, slot) in self.keys.iter().enumerate() {
                slot.store(
                    curve
                        .command_for(MusicalPitch::new(key as f64).unwrap())
                        .get()
                        .to_bits(),
                    Relaxed,
                );
            }
        }
        self.active.store(curve.is_some(), Relaxed);
        self.map_version.fetch_add(1, Release);
    }
    pub fn version(&self) -> u64 {
        self.map_version.load(Acquire)
    }
    pub fn set_target(&self, target: Option<f64>) {
        let bits = target.unwrap_or(f64::NAN).to_bits();
        if self.target.load(Relaxed) != bits && self.target.swap(bits, AcqRel) != bits {
            self.target_version.fetch_add(1, Release);
        }
    }
    pub fn corrected_pitch(&self, target: f64) -> Option<f64> {
        let version = self.version();
        if version % 2 == 1 || !target.is_finite() || !self.active.load(Acquire) {
            return None;
        }
        let low_key = self.low_key.load(Acquire) as usize;
        let high_key = self.high_key.load(Acquire) as usize;
        if low_key >= high_key || high_key > 127 {
            return None;
        }
        let index = (target as usize).clamp(low_key, high_key - 1);
        let lo = f64::from_bits(self.keys[index].load(Acquire));
        let hi = f64::from_bits(self.keys[index + 1].load(Acquire));
        let low = f64::from_bits(self.low_command.load(Acquire));
        let high = f64::from_bits(self.high_command.load(Acquire));
        if version != self.version() {
            return None;
        }
        Some((lo + (target - index as f64) * (hi - lo)).clamp(low, high))
    }
    pub(crate) fn drive(&self, gate: bool, from: f64, to: f64, seconds: f64) -> u64 {
        self.serial.fetch_add(1, AcqRel);
        self.gate.store(gate, Relaxed);
        self.from.store(from.to_bits(), Relaxed);
        self.to.store(to.to_bits(), Relaxed);
        self.seconds.store(seconds.to_bits(), Relaxed);
        self.serial.fetch_add(1, Release) + 1
    }
    pub fn command(&self) -> Option<Drive> {
        let serial = self.serial.load(Acquire);
        if serial % 2 == 1 {
            return None;
        }
        let v = Drive {
            serial,
            gate: self.gate.load(Acquire),
            from: f64::from_bits(self.from.load(Acquire)),
            to: f64::from_bits(self.to.load(Acquire)),
            seconds: f64::from_bits(self.seconds.load(Acquire)),
        };
        (self.serial.load(Acquire) == serial).then_some(v)
    }
}
#[derive(Default)]
pub struct Musician {
    // Serialize complete controller ticks with host/profile recall. The inner
    // status lock alone cannot protect a tick that has already taken a request.
    pub(crate) control: Mutex<()>,
    pub audio: AudioControl,
    pub(crate) status: Mutex<Status>,
    pub(crate) request: Mutex<Option<Operation>>,
}
impl Musician {
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
    pub fn set_settings(&self, value: Settings) {
        let mut status = self.status.lock().unwrap();
        if !status.running {
            status.settings = value;
        }
    }
    pub fn restore(&self, p: Option<Profile>) {
        let _control = self.control.lock().unwrap();
        let mut status = self.status.lock().unwrap();
        *self.request.lock().unwrap() = Some(Operation::Recall);
        self.audio.publish(p.as_ref().map(|p| &p.curve));
        status.running = false;
        status.active_pass = None;
        if let Some(profile) = &p {
            status.settings = profile.settings;
            status.evidence_settings = Some(profile.settings);
            status.points = profile.points.clone();
            status.message = "Calibrated".into()
        } else {
            status.points.clear();
            status.evidence_settings = None;
            status.message = "Uncalibrated".into();
        }
        status.profile = p;
    }
}
