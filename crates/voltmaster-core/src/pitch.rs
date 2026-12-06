use crate::spectrum::{AnalysisWindow, Peak};
use rustfft::{FftPlanner, num_complex::Complex64};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Hertz(pub(crate) f64);
impl Hertz {
    pub fn new(value: f64) -> Result<Self, PitchIssue> {
        (value.is_finite() && value > 0.)
            .then_some(Self(value))
            .ok_or(PitchIssue::OutOfRange)
    }
    pub fn get(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchObservation {
    pub frequency: Hertz,
    /// Range of local phase-slope estimates within this observation.
    pub low: Hertz,
    pub high: Hertz,
    /// Strongest normalised recurrence at the selected period or its multiples.
    pub periodicity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PitchIssue {
    InvalidSampleRate,
    UnsupportedSampleRate,
    TooShort,
    TooLong,
    NoSignal,
    NonFinite,
    Clipped,
    Aperiodic,
    Ambiguous,
    OutOfRange,
}

impl PitchIssue {
    /// These observations can gain evidence from a longer contiguous interval.
    pub fn may_need_longer_window(self) -> bool {
        matches!(self, Self::TooShort | Self::Aperiodic | Self::Ambiguous)
    }
}

/// Worker-side detector. No note name or expected frequency enters the analysis.
pub struct PitchDetector {
    rate: u32,
    planner: FftPlanner<f64>,
    window: Option<AnalysisWindow>,
}

impl PitchDetector {
    pub fn new(sample_rate_hz: u32) -> Result<Self, PitchIssue> {
        if sample_rate_hz == 0 {
            return Err(PitchIssue::InvalidSampleRate);
        }
        if !matches!(sample_rate_hz, 44_100 | 48_000 | 96_000) {
            return Err(PitchIssue::UnsupportedSampleRate);
        }
        Ok(Self {
            rate: sample_rate_hz,
            planner: FftPlanner::new(),
            window: None,
        })
    }

    /// Two consecutive halves supply independent spectral evidence.
    /// At least eight cycles of the inferred fundamental must fit in each.
    pub fn observe(&mut self, mono: &[f32]) -> Result<PitchObservation, PitchIssue> {
        if mono.len() < 256 {
            return Err(PitchIssue::TooShort);
        }
        if mono.len() > self.rate as usize * 4 {
            return Err(PitchIssue::TooLong);
        }
        let mut rails = 0;
        let mut rail_samples = 0;
        for &s in mono {
            if !s.is_finite() {
                return Err(PitchIssue::NonFinite);
            }
            rails = if s.abs() >= 0.99999 { rails + 1 } else { 0 };
            rail_samples += usize::from(rails > 0);
            if rails >= 3 {
                return Err(PitchIssue::Clipped);
            }
        }
        if rail_samples * 100 >= 5 * mono.len() {
            return Err(PitchIssue::Clipped);
        }
        let n = mono.len() / 2;
        let a = &mono[..n];
        let b = &mono[n..2 * n];
        let (mean_a, rms_a) = level(a)?;
        let (mean_b, rms_b) = level(b)?;
        let rate = f64::from(self.rate);
        if self.window.as_ref().is_none_or(|window| window.n != n) {
            self.window = Some(AnalysisWindow::new(n, &mut self.planner));
        }
        let w = self.window.as_mut().expect("window prepared above");
        w.correlation(a, mean_a);
        let coarse = w.period();
        let first = w.peaks(a, mean_a, rate);
        let second = w.peaks(b, mean_b, rate);
        let dominant = |peaks: &[Peak]| {
            peaks
                .iter()
                .copied()
                .max_by(|a, b| a.magnitude.total_cmp(&b.magnitude))
        };
        let anchor = dominant(&second).ok_or(PitchIssue::Aperiodic)?;
        let resolution = rate / n as f64;
        if anchor.hz < 8. * resolution {
            return Err(PitchIssue::TooShort);
        }
        coarse.ok_or(PitchIssue::Aperiodic)?;
        let divisor = harmonic_divisor(&second, anchor, resolution)?;
        let f0 = anchor.hz / f64::from(divisor);
        if f0 < 8. * resolution {
            return Err(PitchIssue::TooShort);
        }
        let first_anchor = dominant(&first).ok_or(PitchIssue::Aperiodic)?;
        let first_hz =
            first_anchor.hz / f64::from(harmonic_divisor(&first, first_anchor, resolution)?);
        // This guards a change of pitch identity. The acquisition applies the
        // musician's cents tolerance to the observed variation.
        if cents_between(first_hz, f0).abs() > 50. {
            return Err(PitchIssue::Ambiguous);
        }

        if weak_alternative(&first, &second, anchor.magnitude, f0, resolution) {
            return Err(PitchIssue::Ambiguous);
        }

        // A sampled raw peak can land between octave hypotheses at very high
        // pitches. Verify actual recurrence at the spectrally supported period.
        let periodicity = w.recurrence(rate / f0);
        if periodicity < 0.80 {
            return Err(PitchIssue::Ambiguous);
        }
        let refined = phase_frequency(&first, anchor, resolution, w)? / f64::from(divisor);
        let has_first = second.iter().any(|p| {
            p.magnitude >= 0.04 * anchor.magnitude
                && harmonic_number(p.hz, f0, resolution) == Some(1)
        });
        if !has_first {
            // A missing fundamental is inferred from multiple partials.
            // Independently refine their implied fundamentals before certifying it.
            for &p in second
                .iter()
                .filter(|p| p.bin != anchor.bin && p.magnitude >= 0.2 * anchor.magnitude)
            {
                let harmonic =
                    harmonic_number(p.hz, f0, resolution).ok_or(PitchIssue::Ambiguous)?;
                let implied = phase_frequency(&first, p, resolution, w)? / f64::from(harmonic);
                if cents_between(implied, refined).abs() > 1. {
                    return Err(PitchIssue::Ambiguous);
                }
            }
        }
        if !(4.0..=13_000.).contains(&refined) {
            return Err(PitchIssue::OutOfRange);
        }

        // Below the peak-selection floor, a coherent half-frequency line is
        // still evidence against accepting the upper octave.
        let half = refined / 2.;
        let z_a = windowed_line(a, mean_a, half / rate);
        let z_b = windowed_line(b, mean_b, half / rate);
        if z_a.norm() > 0.003 * rms_a
            && z_b.norm() > 0.003 * rms_b
            && wrap(z_b.arg() - z_a.arg() - TAU * half / resolution).abs() < 0.3
        {
            return Err(PitchIssue::Ambiguous);
        }
        let (low, high) = phase_range(
            &mono[..2 * n],
            (mean_a + mean_b) / 2.,
            rms_a.min(rms_b),
            rate,
            refined,
            divisor,
        )?;
        Ok(PitchObservation {
            frequency: Hertz(refined),
            low: Hertz(low),
            high: Hertz(high),
            periodicity,
        })
    }
}

// The same FFT bin in consecutive windows tracks phase advance across many
// cycles. The interpolated peak resolves the integer cycle count.
fn phase_frequency(
    first: &[Peak],
    peak: Peak,
    resolution: f64,
    spectrum: &AnalysisWindow,
) -> Result<f64, PitchIssue> {
    let matched = first
        .iter()
        .min_by(|a, b| (a.hz - peak.hz).abs().total_cmp(&(b.hz - peak.hz).abs()))
        .ok_or(PitchIssue::Ambiguous)?;
    if (matched.hz - peak.hz).abs() > (0.03 * peak.hz).max(0.2 * resolution) {
        return Err(PitchIssue::Ambiguous);
    }
    let advance = spectrum.phase(matched.bin) - matched.phase;
    // Phase advance spans the centres of both halves, so its frequency belongs
    // to the full frame's midpoint. During a ramp, using the second half alone
    // can select an adjacent whole-cycle count and shift the result by one bin.
    let midpoint = (matched.hz + peak.hz) * 0.5;
    let residual = wrap(advance - TAU * midpoint / resolution);
    Ok(midpoint + residual * resolution / TAU)
}

pub(crate) fn cents_between(a: f64, b: f64) -> f64 {
    1200. * (a / b).log2()
}

fn wrap(radians: f64) -> f64 {
    (radians + PI).rem_euclid(TAU) - PI
}

fn level(x: &[f32]) -> Result<(f64, f64), PitchIssue> {
    let mean = x.iter().map(|&v| f64::from(v)).sum::<f64>() / x.len() as f64;
    let rms = (x
        .iter()
        .map(|&v| (f64::from(v) - mean).powi(2))
        .sum::<f64>()
        / x.len() as f64)
        .sqrt();
    if rms < 1e-5 {
        return Err(PitchIssue::NoSignal);
    }
    Ok((mean, rms))
}

fn harmonic_divisor(peaks: &[Peak], anchor: Peak, resolution: f64) -> Result<u32, PitchIssue> {
    // Highest fundamental supported by all prominent partials. Limiting how
    // far we infer a missing first partial avoids arbitrary low common divisors.
    let strong = || {
        peaks
            .iter()
            .filter(|p| p.magnitude >= 0.04 * anchor.magnitude)
    };
    let lowest = strong().next().ok_or(PitchIssue::Aperiodic)?.hz;
    for divisor in 1..=32 {
        let hz = anchor.hz / f64::from(divisor);
        if lowest / hz > 4.1 {
            continue;
        }
        if strong().all(|p| harmonic_number(p.hz, hz, resolution).is_some()) {
            return Ok(divisor);
        }
    }
    Err(PitchIssue::Ambiguous)
}

fn harmonic_number(partial: f64, fundamental: f64, resolution: f64) -> Option<u32> {
    let multiple = (partial / fundamental).round();
    let allowance = (0.004 * partial)
        .min(0.055 * fundamental)
        .max(0.12 * resolution);
    (multiple >= 1. && (partial - multiple * fundamental).abs() <= allowance)
        .then_some(multiple as u32)
}

// A weak partial need not be at the lower fundamental itself. For example,
// the third harmonic distinguishes 2f+3f from a true upper-octave signal.
// Require a resolved line in both intervals. Other weak lines may be FM
// sidebands; their pitch excursions are measured by local phase slopes.
fn weak_alternative(
    first: &[Peak],
    second: &[Peak],
    strongest: f64,
    hz: f64,
    resolution: f64,
) -> bool {
    second
        .iter()
        .filter(|p| p.magnitude < 0.04 * strongest)
        .any(|p| {
            harmonic_number(p.hz, hz, resolution).is_none()
                && [2, 3, 4].into_iter().any(|divisor| {
                    harmonic_number(p.hz, hz / f64::from(divisor), resolution)
                        .is_some_and(|k| k <= 16 && k % divisor != 0)
                })
                && first
                    .iter()
                    .any(|q| (q.hz - p.hz).abs() < (0.002 * p.hz).max(0.12 * resolution))
        })
}

// Follow the strongest verified partial within the frame. A single frequency
// averaged over a whole number of vibrato cycles can look perfectly steady.
fn phase_range(
    x: &[f32],
    mean: f64,
    rms: f64,
    rate: f64,
    hz: f64,
    harmonic: u32,
) -> Result<(f64, f64), PitchIssue> {
    // Three whole fundamental cycles place neighbouring harmonics at
    // zeros of the squared-Hann taper, while retaining faster variation.
    let width = (3. * rate / hz).max(0.0125 * rate).round() as usize;
    let width = width.clamp(32, x.len() / 2);
    let anchor = hz * f64::from(harmonic);
    let mut low = hz;
    let mut high = hz;
    let mut previous = None;
    // Keep adjacent phase readings at most 10 ms apart on long low-note
    // frames, so a 10 Hz modulation cannot alias to a steady centre.
    let steps = (x.len() - width).div_ceil((0.010 * rate) as usize).max(6);
    for step in 0..=steps {
        let start = step * (x.len() - width) / steps;
        let line = windowed_line(&x[start..start + width], mean, anchor / rate);
        if line.norm() < 0.04 * rms {
            return Err(PitchIssue::Ambiguous);
        }
        let phase = line.arg();
        if let Some((prior_frame, prior_phase)) = previous {
            let seconds = (start - prior_frame) as f64 / rate;
            let residual = wrap(phase - prior_phase - TAU * anchor * seconds);
            let local = hz + residual / (TAU * seconds * f64::from(harmonic));
            if local <= 0. {
                return Err(PitchIssue::Ambiguous);
            }
            low = low.min(local);
            high = high.max(local);
        }
        previous = Some((start, phase));
    }
    Ok((low, high))
}

fn windowed_line(x: &[f32], mean: f64, cycles_per_sample: f64) -> Complex64 {
    let rotation = Complex64::from_polar(1., -TAU * cycles_per_sample);
    let taper_step = Complex64::from_polar(1., TAU / (x.len() - 1) as f64);
    let mut carrier = Complex64::new(1., 0.);
    let mut taper = carrier;
    let mut sum = Complex64::default();
    for &v in x {
        let hann = 0.5 * (1. - taper.re);
        sum += carrier * ((f64::from(v) - mean) * hann * hann);
        carrier *= rotation;
        taper *= taper_step;
    }
    sum * (16. / (3. * x.len() as f64))
}
