use crate::transport::Mode;
use crate::{Controller, Row, Settings, worker::Model};
use std::io::{self, Read, Write};
use std::sync::atomic::Ordering::Release;
use voltmaster_core::calibration::*;

const MAGIC: &[u8; 8] = b"VOLTMST\x01";
const MAX_BYTES: usize = 128 * 1024;
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut b = [0; N];
        self.0.read_exact(&mut b)?;
        Ok(b)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.bytes()?))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }
    fn f64(&mut self) -> io::Result<f64> {
        Ok(f64::from_le_bytes(self.bytes()?))
    }
    fn f32(&mut self) -> io::Result<f32> {
        Ok(f32::from_le_bytes(self.bytes()?))
    }
    fn flag(&mut self) -> io::Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("Invalid state flag")),
        }
    }
    fn text(&mut self) -> io::Result<String> {
        let n = usize::from(self.u16()?);
        let (s, rest) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("Truncated state text"))?;
        self.0 = rest;
        String::from_utf8(s.to_vec()).map_err(|_| invalid("Invalid state text"))
    }
    fn grid(&mut self) -> io::Result<CalibrationGrid> {
        CalibrationGrid::new(self.u8()?, self.u8()?, self.u8()?)
            .map_err(|_| invalid("Invalid note grid"))
    }
}
fn text(out: &mut Vec<u8>, s: &str) -> io::Result<()> {
    out.extend(
        u16::try_from(s.len())
            .map_err(|_| invalid("State text is too long"))?
            .to_le_bytes(),
    );
    out.extend(s.as_bytes());
    Ok(())
}
fn grid(out: &mut Vec<u8>, g: CalibrationGrid) {
    let (a, b, c) = g.parts();
    out.extend([a, b, c]);
}

struct Saved {
    settings: Settings,
    grid: CalibrationGrid,
    tolerance: f64,
    active: bool,
    message: String,
    rows: Vec<Row>,
}
impl Saved {
    fn from_model(m: &Model) -> Self {
        let report = m.engine.report();
        let running = m.engine.action().is_some();
        let mut rows = Vec::new();
        if !running {
            if let Some(report) = report {
                if let Some(last) = report.trials.last() {
                    let start = report
                        .trials
                        .partition_point(|p| p.trial.pass < last.trial.pass);
                    rows.extend(report.trials[start..].iter().map(Row::from));
                }
            } else {
                rows.clone_from(&m.restored_rows);
            }
        }
        Self {
            settings: m.settings,
            grid: report
                .map(|r| r.settings.grid())
                .or(m.restored_grid)
                .unwrap_or_else(|| m.settings.validate().unwrap().grid()),
            tolerance: m.report_tolerance(),
            active: !running && m.engine.active_table().is_some(),
            message: if running {
                "Uncalibrated".into()
            } else {
                report
                    .map(super::worker::status)
                    .unwrap_or_else(|| m.message.clone())
            },
            rows,
        }
    }
    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut b = MAGIC.to_vec();
        let s = self.settings;
        b.extend([s.low, s.high, s.step]);
        b.extend(s.tolerance.to_le_bytes());
        b.extend(s.passes.to_le_bytes());
        b.extend(s.settle_ms.to_le_bytes());
        b.push(u8::from(s.bounds.is_some()));
        if let Some(bounds) = s.bounds {
            let (lo, hi) = bounds.limits();
            b.extend(lo.to_le_bytes());
            b.extend(hi.to_le_bytes());
        }
        grid(&mut b, self.grid);
        b.extend(self.tolerance.to_le_bytes());
        b.push(self.active.into());
        text(&mut b, &self.message)?;
        b.extend((self.rows.len() as u16).to_le_bytes());
        for r in &self.rows {
            b.extend(r.pass.to_le_bytes());
            b.push(r.key);
            b.extend(r.output.to_le_bytes());
            for hz in [r.centre, r.low, r.high] {
                b.extend(hz.to_le_bytes());
            }
            b.extend(r.observations.to_le_bytes());
            b.extend(r.first_frame.to_le_bytes());
            b.extend(r.end_frame.to_le_bytes());
            b.push(r.error.is_some().into());
            if let Some(e) = r.error {
                b.extend(e.to_le_bytes());
            }
            b.push(r.in_tolerance.into());
            text(&mut b, r.issue.as_deref().unwrap_or(""))?;
        }
        Ok(b)
    }
    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let mut r = Reader(bytes);
        if &r.bytes::<8>()? != MAGIC {
            return Err(invalid("Unknown VoltMaster project state version"));
        }
        let (low, high, step) = r.grid()?.parts();
        let tolerance = r.f64()?;
        let passes = r.u16()?;
        let settle_ms = r.u16()?;
        let bounds = if r.flag()? {
            Some(
                OutputBounds::new(r.f32()?, r.f32()?)
                    .map_err(|_| invalid("Invalid stored output limits"))?,
            )
        } else {
            None
        };
        let settings = Settings {
            low,
            high,
            step,
            tolerance,
            passes,
            settle_ms,
            bounds,
        };
        settings.validate().map_err(|s| invalid(&s))?;
        let grid = r.grid()?;
        let tolerance = r.f64()?;
        if !tolerance.is_finite() || tolerance <= 0. {
            return Err(invalid("Invalid verification tolerance"));
        }
        let active = r.flag()?;
        let message = r.text()?;
        let n = usize::from(r.u16()?);
        if n > grid.keys().count() || (active && (bounds.is_none() || n != grid.keys().count())) {
            return Err(invalid("Incomplete calibration grid"));
        }
        let mut rows: Vec<Row> = Vec::with_capacity(n);
        for key in grid.keys().take(n) {
            let pass = r.u16()?;
            if pass == 0 || r.u8()? != key || rows.last().is_some_and(|p| p.pass != pass) {
                return Err(invalid("Invalid trial order"));
            }
            let output = r.f32()?;
            let centre = r.f64()?;
            let low = r.f64()?;
            let high = r.f64()?;
            let observations = r.u32()?;
            let first_frame = r.u64()?;
            let end_frame = r.u64()?;
            let error = if r.flag()? { Some(r.f64()?) } else { None };
            let in_tolerance = r.flag()?;
            let issue = r.text()?;
            if !(-1.0..=1.).contains(&output)
                || [centre, low, high].iter().any(|x| !x.is_finite())
                || error.is_some_and(|e| !e.is_finite())
            {
                return Err(invalid("Invalid point values"));
            }
            if let Some(signed_error) = error {
                if !(0. < low
                    && low <= centre
                    && centre <= high
                    && observations >= 2
                    && first_frame < end_frame)
                {
                    return Err(invalid("Invalid pitch observation"));
                }
                let hz = 440. * 2_f64.powf((f64::from(key) - 69.) / 12.);
                if (signed_error - 1200. * (centre / hz).log2()).abs() > 1e-7 {
                    return Err(invalid("Inconsistent measured error"));
                }
                let worst = 1200. * (low / hz).log2().abs().max((high / hz).log2().abs());
                if in_tolerance && worst > tolerance + 1e-9_f64.min(tolerance * 1e-8) {
                    return Err(invalid("Measurement exceeds tolerance"));
                }
            } else if in_tolerance
                || low != 0.
                || centre != 0.
                || high != 0.
                || observations != 0
                || first_frame != 0
                || end_frame != 0
            {
                return Err(invalid("Missing pitch observation"));
            }
            if active && (!in_tolerance || !issue.is_empty()) {
                return Err(invalid("Unverified calibration point"));
            }
            rows.push(Row {
                pass,
                key,
                output,
                centre,
                low,
                high,
                observations,
                first_frame,
                end_frame,
                error,
                in_tolerance,
                issue: (!issue.is_empty()).then_some(issue),
            });
        }
        if !r.0.is_empty() {
            return Err(invalid("Unexpected trailing project state"));
        }
        Ok(Self {
            settings,
            grid,
            tolerance,
            active,
            message,
            rows,
        })
    }
}
impl Controller {
    pub(crate) fn save_to(&self, mut stream: impl Write) -> io::Result<()> {
        let saved = {
            let mut m = self.lock();
            self.settle_interruption(&mut m);
            Saved::from_model(&m)
        };
        stream.write_all(&saved.encode()?)
    }
    pub(crate) fn load_from(&self, stream: impl Read) -> io::Result<()> {
        let mut b = Vec::new();
        stream.take(MAX_BYTES as u64 + 1).read_to_end(&mut b)?;
        if b.len() > MAX_BYTES {
            return Err(invalid("Project state exceeds the supported size"));
        }
        let mut saved = Saved::decode(&b)?;
        let mut m = self.lock();
        saved.settings.bounds = match (saved.settings.bounds, m.settings.bounds) {
            (Some(a), Some(b)) => {
                let (l, h) = a.limits();
                let (x, y) = b.limits();
                Some(OutputBounds::new(l.max(x), h.min(y)).map_err(|_| {
                    invalid("Stored and current output limits have no usable overlap")
                })?)
            }
            (a, b) => a.or(b),
        };
        let engine = if saved.active {
            let bounds = saved
                .settings
                .bounds
                .ok_or_else(|| invalid("No output limits for a calibrated table"))?;
            let (lo, hi) = bounds.limits();
            if let Some(p) = saved.rows.iter().find(|p| !(lo..=hi).contains(&p.output)) {
                return Err(invalid(&format!(
                    "MIDI {} exceeds the current output limits",
                    p.key
                )));
            }
            let outputs: Vec<_> = saved.rows.iter().map(|p| p.output).collect();
            Calibration::from_table(
                CalibrationTable::from_outputs(saved.grid, bounds, &outputs)
                    .map_err(|_| invalid("Invalid calibrated table"))?,
            )
        } else {
            Calibration::default()
        };
        self.live.store(0, Release);
        m.pending = None;
        m.engine = engine;
        m.settings = saved.settings;
        m.restored_grid = Some(saved.grid);
        m.restored_tolerance = saved.tolerance;
        m.restored_rows = saved.rows;
        m.message = saved.message;
        self.audio.publish(
            m.engine
                .active_table()
                .cloned()
                .map_or(Mode::Idle, Mode::Play),
        );
        Ok(())
    }
}
