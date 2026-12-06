# Milestone 2 pitch measurement

**Offline results, 2 December 2026.** The Rust detector accepted all 3,433 held-out synthetic pitch cases across 44.1, 48 and 96 kHz. The largest absolute error was **0.0537 cents**, on a noisy saw at MIDI 54. The 305 clean cases in the specified 48 kHz acceptance range (five waveforms, MIDI 36–96) all met the one-cent requirement. Their worst error was **0.00068 cents**. A recording of the direct oscillator return is still needed to measure accuracy, settling and wander on the Fireface.

## Accuracy and coverage

Errors below are absolute differences from the generated fundamental. Percentiles use the nearest rank. All figures here measure the detector's centre estimate. They do not measure how closely the oscillator tracks a requested note.

| Sample rate | Accepted / pitched trials | Median cents | 95th percentile cents | Worst cents | Octave / other errors over 50 cents |
| --- | ---: | ---: | ---: | ---: | ---: |
| 44.1 kHz | 1,137 / 1,137 | 0.000005 | 0.00743 | 0.05368 | 0 / 0 |
| 48 kHz | 1,143 / 1,143 | 0.000004 | 0.00571 | 0.05001 | 0 / 0 |
| 96 kHz | 1,153 / 1,153 | 0.000004 | 0.00471 | 0.05015 | 0 / 0 |

All three rates covered MIDI 0–127 inclusive on detuned sine, triangle, saw, square, 12.5% pulse and noisy saw. The synthesiser included up to 32 harmonics strictly below Nyquist. High notes therefore have fewer partials. The three challenge families below include only trials where the fixture retains its defining harmonics and the actual pitch is within the detector's 4–13,000 Hz analysis range. Every listed key passed.

| Signal | 44.1 kHz source MIDI keys | 48 kHz source MIDI keys | 96 kHz source MIDI keys |
| --- | --- | --- | --- |
| Fundamental at one tenth the second harmonic's amplitude | 0–124 | 0–126 | 0–127 |
| Missing first harmonic, second and third present | 0–117 | 0–119 | 0–127 |
| Even-only second and fourth harmonics, actual pitch an octave above source | 0–112 | 0–114 | 0–115 |

Each case varied starting phase, gain and detuning by a deterministic draw from the held-out seed. Detuning spanned ±19 cents and gain was applied to a tone normalised to 0.6 peak. The noise case added seeded uniform noise up to ±0.0125 before scaling. Separate octave-offset trials included signals physically an octave above or below their intended note. The detector received only samples and sample rate. The matrix's actual labelled frequencies spanned 4.0565–12,627.82 Hz. Additional sine fixtures checked 4.025 and 12,995 Hz at each rate. Rates outside the three measured settings return an explicit error.

At each sample rate four independent white-noise traces, silence, a DC level, a heavily rail-clipped sine and a pair of inharmonic tones yielded **zero false accepts in 24 unpitched or unsuitable controls** overall. An out-of-band 14,927 Hz sine was also rejected at all three rates. Additional tests cover nonfinite samples, insufficient input, a rectangular square at ±0.5, and clipping at 8 and 12 kHz where the converter stays on a rail for fewer than three consecutive samples. Rail occupancy of 5% or a three-sample run triggers the clipping check.

## Estimator and acquisition

The earlier study found that raw YIN and McLeod each accepted the same 28 weak-fundamental cases an octave high. The core keeps McLeod's normalised correlation as a periodicity check and uses the spacing of spectral peaks in two disjoint four-term Blackman–Harris windows to choose the fundamental. It verifies recurrence at that period or its multiples and refines Hz using phase advance of a matched partial. Weaker lines must rise above the measured spectral noise floor in both intervals to implicate another period. A line at the third harmonic can veto a false octave even when the fundamental component is absent. When the fundamental is missing, strong partials must separately imply pitches within one cent of each other. The Rust tests compare both raw candidates and verify FFT lag calculations against direct sums. [Pilot and method references](m2-period-study.md) · [Detector](../../crates/voltmaster-core/src/pitch.rs)

The first discovery sweep used seed 810273. Its first rejected case was a 44.1 kHz square at MIDI 5, 11.00346 Hz, where 100 ms was insufficient. A separate high-note case had a coarse candidate of 3,982 Hz while its harmonics supported 5,960 Hz. The fixes retain contiguous samples while extending a short or ambiguous first observation and verify the proposed period directly in the correlation curve. An initial holdout used seed 3678140921. The final figures use fresh seed 2010746813 after independent review.

The core requires eight fundamental cycles in each half, a coarse correlation of at least 0.80 and agreement of prominent harmonic series across the two halves. Acquisition starts at 100 ms and can grow one window to four seconds. While a longer first window gathers evidence, it also checks fresh 100 ms intervals for a settled signal after a noisy attack. A successful stability decision requires six consecutive, nonoverlapping usable observations. The report includes the first and last sample positions, centre in Hz, lowest and highest local estimates and peak-to-peak spread in cents. Local phase measurements within each window catch a wobble that would disappear in the window average. Repeated excursions beyond twice the selected tolerance fail the stability test. The calibration engine can later compare this range with the requested pitch.

| Acquisition fixture | Verified result |
| --- | --- |
| 50 ms of stale 220 Hz, 50 ms of transition, then 440 Hz | A supplied 100 ms discard excluded the old signal. Different host block sizes produced the same reported interval and pitch. |
| Repeated steps between −4 and +4 cents | ±2 cents failed with the measured spread. ±6 cents passed the same audio. |
| Continuous 10 Hz wobble at ±4 cents, two starting phases, 440 and 65.4 Hz carriers | ±2 cents failed and ±6 cents passed on each carrier. Short local phase measurements within the longer low-note window exposed the wobble. |
| Continuous 4 Hz wobble at ±9 cents on a 440 Hz carrier | ±2 cents failed, while ±12 cents accepted the same recording with its measured variation. |
| Missing block or new command | Previous observations were discarded. The original deadline held across a gap. |
| Silent return, no incoming buffers, isolated bad observation | Silence produced a signal-loss reason. A clock advance without audio reached timeout. A good run recovered from one silent observation. Repeated alternating dropouts failed, and a continuous good tone after a noisy attack was acquired before its deadline. |

The matrix consumed 0.1–4 s of audio per independent pitch observation. On this Apple Silicon Mac, median analysis time including shorter retries was 0.30 ms, the 95th percentile was 15.31 ms, and the maximum was 78.85 ms. These are release-mode, worker-side timings. A complete stability observation needs at least six windows and may need more time after signal loss. The deadline is an explicit input. Stability tests cover the carrier and modulation combinations in the table. Faster variation near the bottom of the band still needs characterisation. The 100 ms discard above is a test fixture. Actual interface latency and oscillator settling remain to be measured.

The workspace passed 30 ordinary tests. The release matrix passed separately. Formatting, Clippy with warnings treated as errors, and the locked Apple Silicon licence check passed.

## Reproduce

Run from the workspace root. The ignored matrix runs separately in release mode. The optional CSV records the input, verdict, cents error, audio duration and analysis time for each case. [Matrix source](../../crates/voltmaster-core/tests/support/matrix.rs) · [Acquisition tests](../../crates/voltmaster-core/tests/acquisition.rs)

```sh
mkdir -p target/m2-work
cargo test --workspace --locked
VOLTMASTER_BENCH_CSV="$PWD/target/m2-work/final-held-out.csv" cargo test -p voltmaster-core --release --locked --test pitch full_matrix -- --ignored --exact --nocapture
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny --locked check licenses
```

**Direct oscillator recording — unmeasured.** On a settled section of a mono capture, compare the estimate against many manually identified repeated cycles over a known sample span. Report the sample rate, span, number of cycles, endpoint uncertainty and measured variation. The physical pitch output, gate timing and Bitwig return selection also have their own outstanding measurements. [Routing record](m1-routing.md)
