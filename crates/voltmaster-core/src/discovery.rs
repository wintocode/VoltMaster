//! Infer the inverse response of a continuous linear pitch ramp from its audio.
//! The opening and closing holds and every observation share the Listener clock.
use crate::{calibration::CalibrationGrid, correction::*};

#[derive(Debug, Clone, Copy)]
pub struct SweepObservation {
    pub middle: u64,
    pub hz: f64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DiscoveryFailure {
    Timing,
    Signal,
    NonMonotone,
    Coverage { low: f64, high: f64 },
}
pub fn musical_pitch(hz: f64) -> f64 {
    69. + 12. * (hz / 440.).log2()
}
#[derive(Debug)]
pub struct SweepTrace {
    from: f64,
    to: f64,
    rate: u32,
    duration: f64,
    samples: Vec<SweepObservation>,
}
impl SweepTrace {
    pub fn new(
        from: f64,
        to: f64,
        rate: u32,
        duration_frames: f64,
    ) -> Result<Self, DiscoveryFailure> {
        if !(0. ..to).contains(&from)
            || to > 127.
            || !to.is_finite()
            || !duration_frames.is_finite()
            || duration_frames < 1.
            || rate == 0
        {
            return Err(DiscoveryFailure::Timing);
        }
        Ok(Self {
            from,
            to,
            rate,
            duration: duration_frames,
            samples: Vec::new(),
        })
    }
    pub fn push(&mut self, obs: SweepObservation) {
        if obs.hz.is_finite()
            && obs.hz > 0.
            && self.samples.len() < 4096
            && self.samples.last().is_none_or(|p| p.middle < obs.middle)
        {
            self.samples.push(obs);
        }
    }
    pub fn len(&self) -> usize {
        self.samples.len()
    }
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
    pub fn fit_seed(
        &self,
        grid: CalibrationGrid,
        range: CommandRange,
    ) -> Result<CorrectionCurve, DiscoveryFailure> {
        if self.samples.len() < 10 {
            return Err(DiscoveryFailure::Signal);
        }
        let origin = self.samples[0].middle;
        let points: Vec<_> = self
            .samples
            .iter()
            .map(|p| ((p.middle - origin) as f64, musical_pitch(p.hz)))
            .collect();
        if points
            .windows(2)
            .any(|w| w[1].0 - w[0].0 > f64::from(self.rate) * 0.8)
        {
            return Err(DiscoveryFailure::Timing);
        }
        let median3 = |s: &[(f64, f64)]| {
            let mut p = [s[0].1, s[1].1, s[2].1];
            p.sort_by(f64::total_cmp);
            p[1]
        };
        let low = median3(&points[..3]);
        let high = median3(&points[points.len() - 3..]);
        if high - low < 0.5 {
            return Err(DiscoveryFailure::NonMonotone);
        }
        if points.windows(2).any(|w| w[0].1 - w[1].1 > 0.6) {
            return Err(DiscoveryFailure::NonMonotone);
        }
        let (key_low, key_high, _) = grid.parts();
        if low > f64::from(key_low) + 0.15 || high < f64::from(key_high) - 0.15 {
            return Err(DiscoveryFailure::Coverage { low, high });
        }
        // Extrapolate from the first and last moving intervals to the two acoustic
        // holds. This removes constant return delay and arbitrary clock origins.
        let band = ((high - low) * 0.15).clamp(0.35, 3.);
        let anchor = |edge: f64, sign: f64| -> Option<f64> {
            let span: Vec<_> = points
                .iter()
                .filter(|(_, p)| {
                    let d = (*p - edge) * sign;
                    d >= band * 0.06 && d <= band
                })
                .collect();
            if span.len() < 2 {
                return None;
            }
            let n = span.len() as f64;
            let avg_t = span.iter().map(|v| v.0).sum::<f64>() / n;
            let avg_p = span.iter().map(|v| v.1).sum::<f64>() / n;
            let variance = span.iter().map(|v| (v.0 - avg_t).powi(2)).sum::<f64>();
            let slope = span
                .iter()
                .map(|v| (v.0 - avg_t) * (v.1 - avg_p))
                .sum::<f64>()
                / variance;
            (slope > 0.).then_some(avg_t + (edge - avg_p) / slope)
        };
        let start = anchor(low, 1.).ok_or(DiscoveryFailure::Timing)?;
        let end = anchor(high, -1.).ok_or(DiscoveryFailure::Timing)?;
        let uncertainty =
            (end - start - self.duration).abs() * (self.to - self.from) / self.duration * 0.5;
        if !uncertainty.is_finite() || uncertainty > 0.25 {
            return Err(DiscoveryFailure::Timing);
        }
        let start = (start + end - self.duration) * 0.5;
        let mut knots = Vec::new();
        for key in grid.keys() {
            let target = f64::from(key);
            let command = if target <= low {
                self.from
            } else if target >= high {
                self.to
            } else {
                let pair = points
                    .windows(2)
                    .find(|s| s[0].1 <= target && target <= s[1].1 && s[1].1 > s[0].1)
                    .ok_or(DiscoveryFailure::Signal)?;
                let frame = pair[0].0
                    + (target - pair[0].1) * (pair[1].0 - pair[0].0) / (pair[1].1 - pair[0].1);
                self.from + (self.to - self.from) * ((frame - start) / self.duration).clamp(0., 1.)
            };
            knots.push(
                range
                    .clamp(command)
                    .map_err(|_| DiscoveryFailure::Coverage { low, high })?,
            );
        }
        CorrectionCurve::from_knots(grid, &knots, range).map_err(|_| DiscoveryFailure::NonMonotone)
    }
}
