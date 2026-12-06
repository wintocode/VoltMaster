use rustfft::{Fft, FftPlanner, num_complex::Complex64};
use std::{f64::consts::TAU, sync::Arc};

pub(crate) struct AnalysisWindow {
    pub n: usize,
    forward: Arc<dyn Fft<f64>>,
    inverse: Arc<dyn Fft<f64>>,
    bins: Vec<Complex64>,
    scratch: Vec<Complex64>,
    prefix: Vec<f64>,
    taper: Vec<f64>,
    nsdf: Vec<f64>,
}

#[derive(Clone, Copy)]
pub(crate) struct Peak {
    pub hz: f64,
    pub magnitude: f64,
    pub bin: usize,
    pub phase: f64,
}

fn vertex(left: f64, mid: f64, right: f64) -> (f64, f64) {
    let curvature = left - 2. * mid + right;
    let offset = if curvature.abs() < f64::EPSILON {
        0.
    } else {
        ((left - right) / (2. * curvature)).clamp(-0.5, 0.5)
    };
    (offset, mid + 0.25 * (right - left) * offset)
}

impl AnalysisWindow {
    pub fn new(n: usize, planner: &mut FftPlanner<f64>) -> Self {
        let len = (2 * n).next_power_of_two();
        let forward = planner.plan_fft_forward(len);
        let inverse = planner.plan_fft_inverse(len);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            n,
            forward,
            inverse,
            bins: vec![Complex64::default(); len],
            scratch: vec![Complex64::default(); scratch_len],
            prefix: vec![0.; n + 1],
            taper: (0..n)
                .map(|i| {
                    let t = TAU * i as f64 / (n - 1) as f64;
                    // Four-term Blackman-Harris suppresses sidelobes of a loud
                    // partial enough to inspect much weaker neighbouring lines.
                    0.35875 - 0.48829 * t.cos() + 0.14128 * (2. * t).cos()
                        - 0.01168 * (3. * t).cos()
                })
                .collect(),
            nsdf: vec![0.; n / 2 + 1],
        }
    }

    pub fn bin_hz(&self, rate: f64) -> f64 {
        rate / self.bins.len() as f64
    }

    pub fn correlation(&mut self, x: &[f32], mean: f64) {
        self.bins.fill(Complex64::default());
        for (i, &s) in x.iter().enumerate() {
            let y = f64::from(s) - mean;
            self.bins[i].re = y;
            self.prefix[i + 1] = self.prefix[i] + y * y;
        }
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        for b in &mut self.bins {
            *b = Complex64::new(b.norm_sqr(), 0.);
        }
        self.inverse
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        let scale = 2. / self.bins.len() as f64;
        for (lag, value) in self.nsdf.iter_mut().enumerate() {
            let energy = self.prefix[self.n - lag] + (self.prefix[self.n] - self.prefix[lag]);
            *value = if energy > 0. {
                self.bins[lag].re * scale / energy
            } else {
                0.
            };
        }
    }

    // McLeod key maxima exclude the initial positive lobe at zero delay.
    pub fn period(&self) -> Option<(f64, f64)> {
        let values = &self.nsdf;
        let mut i = values.iter().position(|v| *v <= 0.)?;
        let mut peaks = Vec::new();
        while i + 1 < values.len() {
            if values[i] <= 0. {
                i += 1;
                continue;
            }
            let mut best = i;
            while i + 1 < values.len() && values[i] > 0. {
                if values[i] > values[best] {
                    best = i;
                }
                i += 1;
            }
            if best >= 2 && values[best] >= values[best + 1] {
                let (offset, height) = vertex(values[best - 1], values[best], values[best + 1]);
                peaks.push((best as f64 + offset, height.clamp(0., 1.)));
            }
        }
        let highest = peaks.iter().map(|p| p.1).fold(0., f64::max);
        peaks
            .into_iter()
            .find(|p| p.1 >= (0.93 * highest).max(0.80))
    }

    pub fn recurrence(&self, period: f64) -> f64 {
        (1..=8)
            .filter_map(|k| self.nsdf.get((f64::from(k) * period).round() as usize))
            .copied()
            .fold(0., f64::max)
            .clamp(0., 1.)
    }

    pub fn peaks(&mut self, x: &[f32], mean: f64, rate: f64) -> Vec<Peak> {
        self.bins.fill(Complex64::default());
        for (i, &s) in x.iter().enumerate() {
            self.bins[i].re = (f64::from(s) - mean) * self.taper[i];
        }
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        let half = self.bins.len() / 2;
        let strongest = self.bins[1..=half]
            .iter()
            .map(|b| b.norm_sqr())
            .fold(0., f64::max);
        // A median sample of the spectrum estimates the broadband floor.
        // The amplitude floor also excludes numerical and window sidelobes on
        // clean tones. Both disjoint frames must support the harmonic pattern.
        let mut background = [0.0; 129];
        for (i, power) in background.iter_mut().enumerate() {
            *power = self.bins[1 + i * (half - 1) / 128].norm_sqr();
        }
        let (_, noise, _) = background.select_nth_unstable_by(64, f64::total_cmp);
        let min_power = (strongest * 0.001_f64.powi(2)).max(*noise * 49.0);
        let bin_hz = self.bin_hz(rate);
        let mut peaks = Vec::new();
        for i in 1..half {
            let m = self.bins[i].norm_sqr();
            if m < min_power {
                continue;
            }
            let (a, b) = (self.bins[i - 1].norm_sqr(), self.bins[i + 1].norm_sqr());
            if m <= a || m < b {
                continue;
            }
            let (offset, _) = vertex(a.max(1e-240).ln(), m.ln(), b.max(1e-240).ln());
            peaks.push(Peak {
                bin: i,
                hz: (i as f64 + offset) * bin_hz,
                magnitude: m.sqrt(),
                phase: self.bins[i].arg(),
            });
        }
        peaks
    }

    pub fn phase(&self, bin: usize) -> f64 {
        self.bins[bin].arg()
    }

    // Reference comparison: fixed-anchor YIN uses cross-correlation with the
    // leading half, whereas the shipping NSDF uses a shrinking overlap.
    #[cfg(test)]
    fn yin_difference(&mut self, centered: &[f64]) -> Vec<f64> {
        let anchor = self.n / 2;
        let mut first = vec![Complex64::default(); self.bins.len()];
        self.bins.fill(Complex64::default());
        for (i, &s) in centered.iter().enumerate() {
            self.bins[i].re = s;
            if i < anchor {
                first[i].re = s;
            }
        }
        self.forward
            .process_with_scratch(&mut first, &mut self.scratch);
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        for (v, a) in self.bins.iter_mut().zip(first) {
            *v *= a.conj();
        }
        self.inverse
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        (0..=anchor)
            .map(|lag| {
                self.prefix[anchor] + self.prefix[lag + anchor]
                    - self.prefix[lag]
                    - 2. * self.bins[lag].re / self.bins.len() as f64
            })
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn yin_candidate(raw: &[f64]) -> Option<f64> {
        let mut total = 0.;
        let mut normalized = vec![1.; raw.len()];
        for (lag, &value) in raw.iter().enumerate().skip(1) {
            total += value;
            if total > 0. {
                normalized[lag] = lag as f64 * value / total;
            }
        }
        for i in 2..raw.len() - 2 {
            if normalized[i] > normalized[i - 1] || normalized[i] >= normalized[i + 1] {
                continue;
            }
            let (_, depth) = vertex(normalized[i - 1], normalized[i], normalized[i + 1]);
            if depth < 0.10 {
                let j = (i - 1..=i + 1)
                    .min_by(|&a, &b| raw[a].total_cmp(&raw[b]))
                    .unwrap();
                return Some(j as f64 + vertex(raw[j - 1], raw[j], raw[j + 1]).0);
            }
        }
        None
    }

    #[test]
    fn compare_period_candidates_before_octave_verification() {
        let hz = 436.7084;
        for (first, second, expected) in [(1., 0., hz), (0.1, 1., 2. * hz)] {
            let x: Vec<_> = (0..4096)
                .map(|i| {
                    let phase = TAU * hz * i as f64 / 48000. + 0.17;
                    (first * phase.sin() + second * (2. * phase).sin()) as f32
                })
                .collect();
            let mean = x.iter().map(|&s| f64::from(s)).sum::<f64>() / x.len() as f64;
            let y: Vec<_> = x.iter().map(|&s| f64::from(s) - mean).collect();
            let mut fft = AnalysisWindow::new(x.len(), &mut FftPlanner::new());
            fft.correlation(&x, mean);
            let mcleod = fft.period().unwrap().0;
            let yin = yin_candidate(&fft.yin_difference(&y)).unwrap();
            for period in [mcleod, yin] {
                assert!((1200. * (48000. / (period * expected)).log2()).abs() < 3.);
            }
        }
    }

    #[test]
    fn lag_curves_match_direct_sums_on_odd_frame() {
        let x: Vec<f32> = (0..151)
            .map(|i| ((i as f64 * 0.27).sin() + 0.31 * (i as f64 * 1.13).cos()) as f32)
            .collect();
        let mut fft = AnalysisWindow::new(x.len(), &mut FftPlanner::new());
        let mean = x.iter().map(|&s| f64::from(s)).sum::<f64>() / x.len() as f64;
        let centered: Vec<_> = x.iter().map(|&s| f64::from(s) - mean).collect();
        fft.correlation(&x, mean);
        let yin = fft.yin_difference(&centered);
        for lag in 1..x.len() / 2 {
            let (mut prod, mut energy, mut diff) = (0., 0., 0.);
            for i in 0..x.len() - lag {
                let (a, b) = (centered[i], centered[i + lag]);
                prod += a * b;
                energy += a * a + b * b;
                if i < x.len() / 2 {
                    diff += (a - b) * (a - b);
                }
            }
            assert!(
                (fft.nsdf[lag] - 2. * prod / energy).abs() < 1e-10,
                "lag {lag}"
            );
            assert!((yin[lag] - diff).abs() < 1e-9, "lag {lag}");
        }
    }
}
