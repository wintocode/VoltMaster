# Milestone 3 calibration engine

**Offline results, 2–3 December 2026.** Three independent calibrations of the same simulated oscillator each brought all six selected notes within ±2 cents in three sweeps. The widest measured deviation from a target was **0.803 cents**. The largest difference between runs at the same note was **0.0012 cents** in the oscillator model. Physical oscillator accuracy, repeatability and the usable Fireface range still require recordings.

## Closed-loop audio test

Each run started from scratch and calibrated MIDI 36–96 in octave steps at 48 kHz. The worker received mono audio from an oscillator whose tuning offset, tracking slope and curvature differed from the starting estimate. The generator used `65 + 86u + 8u²` for pitch in semitones at digital output `u`. The engine started with `70 + 100u` and bounds of ±0.5. These numbers belong to the simulation.

After each command the simulator held the old pitch for 20 ms and took another 30 ms to reach the new frequency. The acquisition worker discarded that interval and received irregular audio blocks. Each run varied starting phase and broadband noise. The solver saw only the pitch worker’s measurements. After calibration the test evaluated the independent oscillator equation at each final output. [Audio fixture and scorer](../../crates/voltmaster-core/tests/calibration_audio.rs)

| MIDI note | Model error, seed 6043 (cents) | Seed 36191 | Seed 81173 | Largest difference between runs (cents) |
| ---: | ---: | ---: | ---: | ---: |
| 36 | +0.038923 | +0.040121 | +0.040121 | 0.001198 |
| 48 | −0.065541 | −0.065294 | −0.065541 | 0.000247 |
| 60 | −0.326608 | −0.326830 | −0.326544 | 0.000285 |
| 72 | −0.183153 | −0.183088 | −0.183478 | 0.000390 |
| 84 | −0.193205 | −0.193205 | −0.193205 | 0.000000 |
| 96 | −0.800763 | −0.800763 | −0.800763 | 0.000000 |

The worst measured errors at either edge of the observed pitch range were 0.802411, 0.801844 and 0.802210 cents respectively. Every sweep visited exactly the six listed notes. Keys between them receive linearly interpolated digital outputs and have no measured accuracy claim.

## Convergence and termination

- An exact seed completed on the first sweep. A wrong offset and scale on a linear oscillator took two, including a case with one gross error in the first seven readings. Recalibrate reused the verified part of a previous curve and retained its curvature during the first overall correction.
- In a separate 72-case numerical test, every reachable combination of three digital routes, three curvatures, two initial estimates and four grids converged within five sweeps. The largest independently scored error was 1.976378 cents at ±2 cents. Grids included semitones, octaves, two octaves and five-semitone steps. The routes used positive-only, negative-only and asymmetric bipolar output ranges.
- A usable first sweep estimates the signed pitch slope by the median of pairwise slopes and the offset by the median intercept. A flat or reversed response receives one bounded retry at the same selected notes. Later corrections use measured brackets, a secant estimate and bisection when necessary. Unbracketed local corrections are limited to a quarter of the configured digital span per sweep.
- A centred ±4-cent wander failed at ±2 and passed at ±6. A range from −1 to +2.5 cents failed a one-pass run at ±2. The report retains the centre, extrema, sample interval and pass for each usable point. Silence, clipping, persistent ambiguity, instability, pass exhaustion and lack of representable progress have separate evidence or failure reasons.
- The engine identified an unreachable high note after two consecutive measurements at the upper limit. Both measured extremes count when a stable oscillator lies partly outside the tolerance at a limit. A point exactly on the tolerance boundary passes. A model that initially predicted outputs outside both limits subsequently tuned all its reachable notes.
- Independent review identified an old measurement that could be accepted by a replacement controller and an outlier that could stall later corrections. Each run now has a process-wide ID. Local corrections use the current sweep and the immediately preceding trial for the same note. Regression tests cover an isolated octave error on the first sweep and a two-semitone error on the second. Playback lookup at any measured key returns its exact stored sample. Failed or cancelled calibration clears the active table and commands zero. A validated table can be supplied again explicitly. [Solver and lifecycle tests](../../crates/voltmaster-core/src/calibration/tests.rs)

The final workspace run passed all 52 ordinary tests. The separate release sweep passed all 3,433 synthetic pitch cases. Formatting, Clippy with warnings treated as errors and the locked licence check also passed.

## Reproduce

```sh
cargo test -p voltmaster-core --release --locked --test calibration_audio -- --nocapture
cargo test -p voltmaster-core --lib --locked calibration -- --nocapture
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny --locked check licenses
```

**Bitwig and Fireface bench check pending.** Bitwig lists VoltMaster Routing Probe. The calibration engine runs in the Rust core. The physical test calls for three calibrations of one unchanged oscillator from its direct RME return, recording the result of each attempt. The Bitwig controls and installable calibration instrument are part of the next milestone. [Routing evidence](m1-routing.md) · [Calibration plan](../superpowers/plans/2026-12-02-milestone-3-offline-calibration.md)
