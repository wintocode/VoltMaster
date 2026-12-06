use std::f64::consts::TAU;
use voltmaster_core::calibration::{
    Calibration, CalibrationGrid, CalibrationMode, CalibrationSettings, NominalScale, OutputBounds,
    RunOutcome,
};
use voltmaster_core::{Acquisition, AcquisitionStatus};

const RATE: u32 = 48_000;
const KEYS: [u8; 6] = [36, 48, 60, 72, 84, 96];
const LAG: u64 = 960;
const SETTLE: u64 = 1440;

// Forward model in semitones. The solver sees only the audio produced by its commands.
fn oscillator_pitch(output: f32) -> f64 {
    let u = f64::from(output);
    65. + 86. * u + 8. * u * u
}

struct AudioRig {
    phase: f64,
    noise: u32,
    clock: u64,
    previous_hz: f64,
    worker: Acquisition,
}

impl AudioRig {
    fn new(seed: u32) -> Self {
        Self {
            phase: f64::from(seed) % TAU,
            noise: seed,
            clock: 0,
            previous_hz: 440.,
            worker: Acquisition::new(RATE).unwrap(),
        }
    }

    fn sample(&mut self, hz: f64) -> f32 {
        self.phase = (self.phase + TAU * hz / f64::from(RATE)) % TAU;
        self.noise = self
            .noise
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let noise = f64::from(self.noise) / f64::from(u32::MAX) - 0.5;
        (0.40 * self.phase.sin()
            + 0.09 * (2. * self.phase + 0.17).sin()
            + 0.04 * (3. * self.phase).sin()
            + 0.0006 * noise) as f32
    }

    fn measure(&mut self, output: f32, tolerance: f64) -> voltmaster_core::Measurement {
        let start = self.clock;
        let deadline = start + 4 * u64::from(RATE);
        self.worker
            .begin(start, LAG + SETTLE, deadline, tolerance)
            .unwrap();
        let hz = 440. * 2_f64.powf((oscillator_pitch(output) - 69.) / 12.);
        let mut block = [0.; 511];
        for size in [127, 511, 13, 256, 89].into_iter().cycle() {
            let n = size.min((deadline - self.clock) as usize);
            for (i, sample) in block[..n].iter_mut().enumerate() {
                let age = self.clock - start + i as u64;
                let fraction = (age.saturating_sub(LAG) as f64 / SETTLE as f64).min(1.);
                *sample = self.sample(self.previous_hz + (hz - self.previous_hz) * fraction);
            }
            let verdict = self.worker.push(self.clock, &block[..n]);
            self.clock += n as u64;
            match verdict {
                AcquisitionStatus::Pending => assert!(self.clock < deadline),
                AcquisitionStatus::Failed(issue) => panic!("output {output} at {hz} Hz: {issue:?}"),
                AcquisitionStatus::Measured(m) => {
                    assert!(m.first_frame >= start + LAG + SETTLE && m.end_frame <= self.clock);
                    self.previous_hz = hz;
                    return m;
                }
            }
        }
        unreachable!()
    }
}

#[test]
fn closed_loop_repeatability_from_delayed_noisy_audio() {
    let config = CalibrationSettings::new(
        CalibrationGrid::new(36, 96, 12).unwrap(),
        OutputBounds::new(-0.5, 0.5).unwrap(),
        2.,
        8,
    )
    .unwrap();
    let mut scores = Vec::new();
    for seed in [6043, 36191, 81173] {
        let mut rig = AudioRig::new(seed);
        let mut engine = Calibration::default();
        engine
            .start(
                config,
                NominalScale::new(70., 100.).unwrap(),
                CalibrationMode::Calibrate,
            )
            .unwrap();
        while let Some(trial) = engine.action() {
            let measurement = rig.measure(trial.output.get(), config.tolerance().get());
            engine.observe(trial.id, Ok(measurement));
            assert!(engine.report().unwrap().trials.len() <= 8 * KEYS.len());
        }
        let report = engine.report().unwrap();
        assert_eq!(report.outcome, RunOutcome::Succeeded, "{report:?}");
        for pass in report.trials.chunks(KEYS.len()) {
            assert_eq!(pass.iter().map(|p| p.trial.key).collect::<Vec<_>>(), KEYS);
        }
        let table = engine.active_table().unwrap();
        let errors: Vec<_> = KEYS
            .into_iter()
            .zip(table.outputs())
            .map(|(key, out)| 100. * (oscillator_pitch(out.get()) - f64::from(key)))
            .collect();
        assert!(errors.iter().all(|c| c.abs() <= 2.));
        let last = &report.trials[report.trials.len() - KEYS.len()..];
        let mut worst_edge = 0_f64;
        for (p, &key) in last.iter().zip(&KEYS) {
            let m = p.evidence.unwrap();
            let target = 440. * 2_f64.powf((f64::from(key) - 69.) / 12.);
            for edge in [m.low, m.high] {
                worst_edge = worst_edge.max((1200. * (edge.get() / target).log2()).abs());
            }
            assert!(p.in_tolerance);
        }
        assert!(worst_edge <= 2.);
        assert!((report.verified_worst_error().unwrap().get() - worst_edge).abs() < 1e-8);
        eprintln!(
            "seed={seed} sweeps={} measured_worst={worst_edge:.6} signed_model_errors={errors:.6?}",
            report.trials.len() / KEYS.len()
        );
        scores.push(errors);
    }
    let ranges: Vec<_> = (0..KEYS.len())
        .map(|i| {
            let min = scores.iter().map(|s| s[i]).fold(f64::INFINITY, f64::min);
            let max = scores
                .iter()
                .map(|s| s[i])
                .fold(f64::NEG_INFINITY, f64::max);
            max - min
        })
        .collect();
    assert!(ranges.iter().all(|&c| c <= 2.));
    eprintln!("between_run_model_ranges={ranges:.6?}");
}
