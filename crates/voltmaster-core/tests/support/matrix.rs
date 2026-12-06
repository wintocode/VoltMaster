use crate::{
    cents,
    support::{Wave, noise, tone},
};
use std::{
    env,
    fs::File,
    io::{BufWriter, Write},
    time::Instant,
};
use voltmaster_core::PitchDetector;

#[derive(Default)]
struct Totals {
    tested: usize,
    accepted: usize,
    errors: Vec<f64>,
    octaves: usize,
    gross: usize,
    required_failed: usize,
    max_ms: f64,
}

pub(super) fn run() {
    let mut csv =
        env::var_os("VOLTMASTER_BENCH_CSV").map(|p| BufWriter::new(File::create(p).unwrap()));
    if let Some(out) = &mut csv {
        writeln!(out,"rate,key,case,trial_seed,phase,detune_cents,gain,truth_hz,result,cents_error,seconds_audio,analysis_ms").unwrap();
    }
    let mut seed = env::var("VOLTMASTER_SWEEP_SEED")
        .map(|v| v.parse::<u32>().unwrap())
        .unwrap_or(2010746813);
    let mut first_failure = None;
    let mut total_required_failed = 0;
    let mut total_octaves = 0;
    for rate in [44100, 48000, 96000] {
        let mut detector = PitchDetector::new(rate).unwrap();
        for (name, wave, noisy, shift) in [
            ("sine", Wave::Sine, false, 0),
            ("triangle", Wave::Triangle, false, 0),
            ("saw", Wave::Saw, false, 0),
            ("square", Wave::Square, false, 0),
            ("pulse", Wave::Pulse, false, 0),
            ("saw_noise", Wave::Saw, true, 0),
            ("weak_first", Wave::WeakFirst, false, 0),
            ("missing_first", Wave::MissingFirst, false, 0),
            ("even_only", Wave::EvenOnly, false, 0),
            ("target_octave_down", Wave::Sine, false, -12),
            ("target_octave_up", Wave::Sine, false, 12),
        ] {
            let mut t = Totals::default();
            for key in 0..128 {
                if shift != 0 && ![0, 24, 48, 69, 96, 115, 127].contains(&key) {
                    continue;
                }
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let phase = f64::from(seed >> 16) / 65536. * std::f64::consts::TAU;
                let detune = f64::from(seed & 255) / 255. * 38. - 19.;
                let gain = f64::from((seed >> 8) & 255) / 255. * 0.87 + 0.03;
                let source = 440. * 2_f64.powf((f64::from(key + shift - 69) + detune / 100.) / 12.);
                let truth = if wave == Wave::EvenOnly {
                    2. * source
                } else {
                    source
                };
                let highest_required = match wave {
                    Wave::WeakFirst => 2.,
                    Wave::MissingFirst => 3.,
                    Wave::EvenOnly => 4.,
                    _ => 1.,
                };
                if highest_required * source >= f64::from(rate) / 2.
                    || !(4.0..=13_000.).contains(&truth)
                {
                    continue;
                }
                t.tested += 1;
                let required = rate == 48000
                    && shift == 0
                    && (36..=96).contains(&key)
                    && matches!(name, "sine" | "triangle" | "saw" | "square" | "pulse");
                let mut seconds = 0.10_f64;
                let mut elapsed = 0.;
                let result = loop {
                    let mut x = tone(wave, rate, source, seconds, phase);
                    if noisy {
                        let samples = x.len();
                        for (v, n) in x.iter_mut().zip(noise(samples, seed)) {
                            *v += 0.025 * n;
                        }
                    }
                    for v in &mut x {
                        *v *= gain as f32;
                    }
                    let start = Instant::now();
                    let outcome = detector.observe(&x);
                    elapsed += start.elapsed().as_secs_f64() * 1000.;
                    if outcome.is_err_and(|issue| issue.may_need_longer_window()) && seconds < 4. {
                        seconds = (seconds * 2.).min(4.);
                        continue;
                    }
                    break outcome;
                };
                let mut required_ok = false;
                let (finding, error) = match result {
                    Ok(obs) => {
                        let error = cents(obs.frequency.get(), truth);
                        required_ok = error.abs() <= 1.;
                        t.accepted += 1;
                        t.errors.push(error.abs());
                        let octaves = (error / 1200.).round();
                        if octaves != 0. && (error - 1200. * octaves).abs() < 50. {
                            t.octaves += 1;
                        }
                        if error.abs() > 50. {
                            t.gross += 1;
                        }
                        ("ok".to_string(), error.to_string())
                    }
                    Err(issue) => (format!("{issue:?}"), String::new()),
                };
                if required && !required_ok {
                    t.required_failed += 1;
                }
                if !required_ok && first_failure.is_none() {
                    first_failure = Some(format!(
                        "{rate} Hz key {key} {name} seed {seed} {finding} error {error}"
                    ));
                }
                t.max_ms = t.max_ms.max(elapsed);
                if let Some(out) = &mut csv {
                    writeln!(out,"{rate},{key},{name},{seed},{phase},{detune},{gain},{truth},{finding},{error},{seconds},{elapsed:.4}").unwrap();
                }
            }
            t.errors.sort_by(f64::total_cmp);
            let q = |p: f64| {
                t.errors
                    .get(((t.errors.len() as f64 * p).ceil() as usize).saturating_sub(1))
                    .copied()
                    .unwrap_or(0.)
            };
            println!(
                "{rate} {name}: {}/{} accepted, p50 {:.4} p95 {:.4} worst {:.4} cents, {} octave, {} gross, {} required failed, max {:.2} ms",
                t.accepted,
                t.tested,
                q(0.5),
                q(0.95),
                q(1.),
                t.octaves,
                t.gross,
                t.required_failed,
                t.max_ms
            );
            total_required_failed += t.required_failed;
            total_octaves += t.octaves;
        }
    }
    println!("First case outside one cent or rejected: {first_failure:?}");
    assert_eq!(total_octaves, 0, "confidently accepted octave errors");
    assert_eq!(total_required_failed, 0, "48 kHz MIDI 36–96 clean coverage");
}
