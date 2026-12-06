use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
    Pulse,
    WeakFirst,
    MissingFirst,
    EvenOnly,
}

pub fn tone(wave: Wave, rate: u32, hz: f64, seconds: f64, phase: f64) -> Vec<f32> {
    let mut samples = vec![0.; (f64::from(rate) * seconds).round() as usize];
    let mut partial = |k: u32, amplitude: f64, shift: f64| {
        let frequency = hz * f64::from(k);
        if frequency >= 0.5 * f64::from(rate) {
            return;
        }
        let (step_sin, step_cos) = (TAU * frequency / f64::from(rate)).sin_cos();
        let (mut sin, mut cos) = (f64::from(k) * phase + shift).sin_cos();
        for sample in &mut samples {
            *sample += amplitude * sin;
            (sin, cos) = (
                sin * step_cos + cos * step_sin,
                cos * step_cos - sin * step_sin,
            );
        }
    };
    match wave {
        Wave::Triangle | Wave::Saw | Wave::Square | Wave::Pulse => {
            for k in 1..=32u32 {
                let n = f64::from(k);
                match wave {
                    Wave::Saw => partial(k, 1. / n, 0.),
                    Wave::Square if k % 2 != 0 => partial(k, 1. / n, 0.),
                    Wave::Triangle if k % 2 != 0 => {
                        partial(k, (if k % 4 == 1 { 1. } else { -1. }) / (n * n), 0.)
                    }
                    Wave::Pulse => partial(k, (std::f64::consts::PI * n / 8.).sin() / n, TAU / 4.),
                    _ => {}
                }
            }
        }
        Wave::WeakFirst => {
            partial(1, 0.1, 0.);
            partial(2, 1., 0.);
        }
        Wave::Sine => partial(1, 1., 0.),
        Wave::MissingFirst => {
            partial(2, 1., 0.);
            partial(3, 0.7, 0.);
        }
        Wave::EvenOnly => {
            partial(2, 1., 0.);
            partial(4, 0.35, 0.);
        }
    }
    let peak = samples.iter().map(|s| s.abs()).fold(0., f64::max);
    assert!(peak > 0., "fixture needs a representable partial");
    samples
        .into_iter()
        .map(|s| (0.6 * s / peak) as f32)
        .collect()
}

pub fn noise(frames: usize, mut seed: u32) -> Vec<f32> {
    (0..frames)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (f64::from(seed) / 4294967296.0 - 0.5) as f32
        })
        .collect()
}
