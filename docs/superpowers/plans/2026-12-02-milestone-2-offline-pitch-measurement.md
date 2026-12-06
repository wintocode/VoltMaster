# Milestone 2 offline pitch measurement implementation plan

> **For agentic workers** — Use `superpowers:executing-plans` for the agreed native implementation and one independent review. Track progress with the checkboxes.

**Goal** — Given mono return samples and their sample rate, report a defensible fundamental in Hz with its observed variation, or a specific reason a measurement could not be made.

**Architecture** — Build the measurement core as an independent Rust workspace member, called offline on recorded or generated samples. Estimate candidate periods, verify the octave and refine the frequency. A separate acquisition layer admits continuous audio from the current command and combines fresh observations. Its sample-clock interface can later be used by the plug-in's measurement worker.

**Tech stack** — Existing Rust/Cargo workspace, standard Rust for signal generation and scoring, RustFFT 6.4.1 for long-window correlations. The proposed dependency supports Apple Silicon and offers MIT or Apache-2.0 licensing. Check the resolved graph before adoption. [RustFFT manifest](https://docs.rs/crate/rustfft/6.4.1/source/Cargo.toml.orig)

**Design and evidence** — The approved design specifies the detector comparison, selective rejection, longer low-frequency measurements and direct oscillator checks. The pilot supplies regression cases for confidently wrong octaves and fine pitch error. [V1 design](../specs/2026-12-01-voltmaster-v1-design.md) · [Measured pilot](../../validation/m2-period-study.md)

The offline tasks have been exercised on held-out signals. The remaining task requires a direct oscillator recording. [Measurement results](../../validation/m2-pitch.md)

## Global constraints

- The analysis receives samples and sample rate. Frequency estimation must work with an off-target oscillator. Keep the expected note and labels out of the estimator.
- Use the musician's tolerance for judging observed stability. Keep the measured centre, spread, number of observations, and sample interval available. The proposed default calibration tolerance is ±2 cents. The simulation target below reserves some of that budget for calibration error.
- Analyse on a worker or offline. Use bounded observation lengths and deadlines. The existing routing probe remains available for the pending Bitwig/RME bench session.
- Exercise MIDI keys 0–127 wherever the sample rate admits them and measure the band that actually passes. Use recorded direct oscillator audio for the separate hardware verdict.

## Review focus

1. A small fundamental under a loud second harmonic can send both estimators an octave high. Pair it with an even-only waveform that genuinely has the higher pitch.
2. Bright waveforms and short high-note periods can exceed the cents budget even after selecting the correct octave.
3. Missing, nonfinite, heavily rail-clipped and aperiodic signals must yield a useful rejection. A valid square wave with flat tops below the rails must still work.
4. Return latency, settling, an input gap or a new output command can leave a plausible old pitch in the measurement.
5. A stable average can conceal repeated excursions beyond tolerance. Report variation over time and test a genuinely wider tolerance on the same signal.

## Files

| Path | Responsibility |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `crates/voltmaster-core/Cargo.toml`, `crates/voltmaster-core/src/lib.rs` | Register the host-independent core, pin dependencies and expose measurement types |
| `crates/voltmaster-core/src/pitch.rs` | Signal checks, period candidates, octave verification, subsample refinement and a single-window observation |
| `crates/voltmaster-core/src/acquisition.rs` | Continuous sample intervals, settling, deadlines and multi-window stability |
| `crates/voltmaster-core/tests/support/mod.rs`, `tests/pitch.rs`, `tests/acquisition.rs` under the core crate | Labelled signals, held-out matrix, measurement and acquisition tests |
| `THIRD_PARTY_NOTICES.md`, `docs/validation/m2-pitch.md` | Dependency notices and measurement results, including the applicable band and outstanding hardware evidence |

## Task 1 · Establish the labelled corpus

- [x] Register the empty core workspace member and write `fixture_labels_and_octave_controls` before the signal generator. A 250 Hz sine at 48 kHz has 192 samples per period. A mixture of 500 and 750 Hz repeats every 192 samples, while 500 and 1,000 Hz repeat every 96. Check the expected repeats and verify that a half period does differ. Run `cargo test -p voltmaster-core --test pitch fixture_labels_and_octave_controls` and observe the missing fixture failure.
- [x] Implement `tone(wave, sample_rate, hz, seconds, phase) -> Vec<f32>` by integrating instantaneous frequency. Limit harmonic synthesis below Nyquist. Include phases and non-integer periods absent from the pilot. Check waveform duration, amplitude and deterministic noise and rerun the fixture test. Keep reference labels at the test boundary.

## Task 2 · Find and verify the fundamental

- [x] Write failing tests around `PitchDetector::new(sample_rate_hz: u32) -> Result<Self, PitchIssue>` and `observe(&mut self, mono: &[f32]) -> Result<PitchObservation, PitchIssue>`. A successful observation carries a positive frequency in Hz and a periodicity score. Cover the 436.7084 Hz weak-first signal, its genuine upper-octave control, and the missing-first 2:3 harmonic pair. For these clean fixtures require the correct result within one cent. Give the estimator identical samples when the scorer changes the intended target by an octave.
- [x] Implement the YIN difference curve and McLeod normalised correlation as comparison candidates. Verify FFT lag curves against direct sums on short, non-power-of-two frames. Zero-pad sufficiently for linear correlation. Size and reuse work buffers off the audio thread. Pin the selected FFT crate and check its transitive licences. [YIN](https://www.ee.columbia.edu/~dpwe/e6820/papers/deChevK02-yin.pdf) · [McLeod and Wyvill](https://quod.lib.umich.edu/cgi/p/pod/dod-idx/smarter-way-to-find-pitch.pdf?c=icmc%3Bidno%3Dbbp2372.2005.107%3Bformat%3Dpdf)
- [x] Test both octave hypotheses against fresh signal evidence. Look for a repeatable difference between alternating candidate cycles above the measured noise floor. Refine the selected period over multiple cycles and verify on a separate interval. If credible hypotheses remain unresolved, return `Ambiguous`. Compare candidates on the same labelled data and keep the simpler successful path for the core.
- [x] Test silence, DC, NaN/Inf, seeded noise, two equal-strength inharmonic tones and sustained full-scale rail clipping. Require a specific issue and no frequency. Require a normal band-limited square wave at half scale to pass. Exercise empty/short input and invalid sample rate, including zero. Run `cargo test -p voltmaster-core --test pitch --locked`.

## Task 3 · Observe settling and stability on the sample clock

- [x] Drive `Acquisition::begin(command_frame, skip_frames, deadline_frame, tolerance_cents)` and `push(first_frame, mono)` with split blocks at 48 kHz. A fixture returns the old 220 Hz signal for 2,400 frames after a command, transitions for another 2,400 and settles at 440 Hz. Supply 4,800 discard frames in this test. Assert the first accepted interval begins at or after that boundary and reads 440 Hz within one cent. These times are test inputs. The rig's round-trip and settling values still need measurement.
- [x] Start with failing tests for a repeated command, a missing block, and capture ending before enough fresh observations. Implement `Pending`, `Measured` and `Failed` results. Reset accumulated observations on a new command or discontinuity and preserve the absolute deadline across input gaps. Calling `push(deadline_frame, &[])` must report expiry even when no audio arrives. Compare contiguous and irregularly split versions of the same input.
- [x] Test repeated sustained −4/+4 cent plateaus centred on 440 Hz. A ±2 cent tolerance must report instability by the deadline; ±6 cents can pass on the same recording. Also include an isolated unreliable observation and a steady oscillator an octave from the intended note. Compare independent windows over the observation interval, retain the extremes of repeated reliable excursions and expose distinct signal-loss and instability reasons. Choose window lengths and confirmation duration from the tests, including low notes. Run `cargo test -p voltmaster-core --test acquisition --locked`.

## Task 4 · Publish accuracy and the operating band

- [x] Run a held-out matrix at 44.1, 48 and 96 kHz over the MIDI note grid. Include detuning, starting phase, gain, seeded noise, ordinary waveforms, octave challenges and trials an octave off target. Use unseen seeds and phases for the final score. Label the portions physically representable at each rate and keep counts of rejects, octave errors and other large errors. Record median, 95th percentile and worst cents error for accepted cases, plus observation duration and measured processing time.
- [x] As an initial engineering acceptance target, require clean sine, triangle, saw, square and pulse cases for MIDI 36–96 at 48 kHz to return a value within one cent. Report gaps elsewhere by rate and waveform. A rejected clean case counts against coverage. A confidently wrong octave on a labelled case is a failure to investigate. Record the first failing fixture and the applied thresholds before interpreting a rate as supported.
- [x] Run the matrix with `cargo test -p voltmaster-core --release --locked --test pitch full_matrix -- --ignored --exact --nocapture`. Run `cargo test --workspace --locked`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo deny --locked check licenses`. Record the results and the estimator choice in `docs/validation/m2-pitch.md`.
- [ ] Later, replay a direct mono oscillator capture from the RME. Compare settled intervals against independently counted repeated cycles over a long sample span and record the reference uncertainty. Check actual settling and wander. Keep the hardware row open until recordings are available, and the separate Milestone 1 routing verdict open until its live checks pass.
