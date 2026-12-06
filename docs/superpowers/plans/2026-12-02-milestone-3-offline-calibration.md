# Milestone 3 offline calibration implementation plan

> **For agentic workers** — Use `superpowers:executing-plans` for the agreed native implementation, with one independent review. Track each step below.

**Goal** — Starting with an arbitrarily tuned simulated oscillator, find an output for each selected note and establish from fresh measurements that the whole grid meets the musician’s tolerance.

**Architecture** — A host-independent Rust controller issues one trial at a time and consumes the pitch detector’s measured centre and extremes. A test oscillator models pitch as a function of digital output. The oscillator and the scorer are independent of the solver.

**Tech stack** — The existing `voltmaster-core` crate, its Milestone 2 acquisition worker and deterministic Rust tests. The simulation uses dimensionless digital samples. The actual Fireface scale, routing and settling time require bench measurements. [Approved design](../specs/2026-12-01-voltmaster-v1-design.md) · [Pitch measurement results](../../validation/m2-pitch.md)

The offline engine and independent review are complete. The remaining item uses the musician’s physical oscillator. [Calibration results](../../validation/m3-calibration.md)

## Global constraints

- Use twelve-tone equal temperament at A4 = 440 Hz. A grid includes both endpoints, at least two notes and an exact integer number of semitone steps. Every sweep uses precisely those notes. Between them, interpolate digital output linearly in musical pitch.
- Output limits must be finite, ordered, within −1 to +1 and contain zero. The simulated nominal slope is an explicit input. The bench session will establish the default for the physical route.
- Every sweep counts, including the first. A successful sweep confirms both extremes of every point’s measured pitch inside the requested tolerance at the actual output value. ±2 cents is the proposed default. Once a run starts it owns the output. Failure or cancellation clears the active map, returns output to zero and preserves the report.

## Review focus

1. A clipped initial estimate can give several keys the same output and make the inferred slope meaningless.
2. One outlying reading can obscure a rising response. A group of reversed measurements can falsely appear to rise if the fit discards negative slopes.
3. An accurate average can hide excursions outside the tolerance, including excursions on only one side of the target.
4. A proposed output beyond a limit and a measured unreachable note require different evidence.
5. A late measurement from a replaced command or cancelled run can activate the wrong map.

## Task 1 · Define the grid, limits and verified table

**Files** — Create `crates/voltmaster-core/src/calibration.rs` and its sibling `src/calibration/tests.rs`. Export the public calibration types from `src/lib.rs` in the same crate.

- [x] Write `grid_and_bounds`. Check MIDI 48–72 step 12 yields exactly 48, 60 and 72. Reject 48–71 step 12, equal or reversed endpoints, step zero, keys above 127, nonfinite limits and limits that exclude zero. Test positive-only and negative-only routes with zero as an endpoint. Run `cargo test -p voltmaster-core grid_and_bounds` and confirm the missing API.
- [x] Implement `CalibrationGrid::new(low: u8, high: u8, step: u8)` and `OutputBounds::new(low: f32, high: f32)` as checked constructors returning `Result`. Validate finite positive tolerance and a positive pass budget through the same settings constructor for fresh and recalled settings. Rerun the test.
- [x] Test a strictly increasing verified table at MIDI 48, 60 and 72 with outputs −0.30, −0.02 and +0.20. MIDI 54 must interpolate to −0.16 within floating-point precision. Reject repeated outputs and out-of-bounds entries. Implement `CalibrationTable::output_at` and keep the measured grid available separately from interpolated notes. Run `cargo test -p voltmaster-core calibration`.

## Task 2 · Measure and correct a complete sweep

**Files** — Extend `calibration.rs` and `calibration/tests.rs`. Add the test-only oscillator in `src/calibration/tests/oscillator.rs`.

- [x] Write tests that log each requested note and actual `f32` output. For simulated pitch `60 + 48u` in MIDI semitones at output `u`, the correct outputs for 48, 60 and 72 are −0.25, 0 and +0.25. Use bounds ±0.5. Test an exact seed completing on pass one, and a wrong offset and scale converging by pass two. Run `cargo test -p voltmaster-core calibration` and verify the new cases fail.
- [x] Implement `Calibration::start`, `action` and `observe`. A trial identifies the run, command, pass, target key and digital output. A matching result carries `Result<Measurement, AcquisitionFailure>`. Fit the nominal increasing seed inside the bounds. For Recalibrate, seed the overlapping range from the previous table, interpolating between its points and extending with a bounded nominal estimate. Make starting outputs distinct.
- [x] Use reliable pitch centres against the *actual* commands for a robust signed slope and intercept. Require at least two distinct outputs and a credible rising response. If needed, spend a bounded retry on distinct outputs on the same grid. Test a single outlier in a seven-point grid, flat and falling responses, and heavily compressed starting estimates. For a nonlinear seed, correct its overall offset and scale while retaining its curvature. Verify the seeded trial values on an overlapping range.
- [x] Start failing tests for curved tracking (`60 + 48u + 8u²`), bounded measurement noise and slow drift. Correct each point using reliable local slope evidence, a secant step within an observed bracket or its midpoint, and limited steps elsewhere. Keep the proposed sequence increasing. Require every accepted grid point to pass on the same sweep within an eight-pass simulator budget. Rerun the calibration tests and record the chosen correction limits.

## Task 3 · Stop, recover and report

**Files** — Extend `calibration.rs` and `calibration/tests.rs`.

- [x] Start with failing lifecycle tests. With a deliberately wrong seed and one pass available, retain the last measurements and report exhaustion. Also exercise silence, ambiguity, persistent instability, a valid rising oscillator that cannot reach the top target, and legal outputs with no representable correction. Give each failure its own reason. Report unreachable only after a reliable measurement at the limiting output confirms it.
- [x] For each point compare both measured extremes with target Hz in cents. Test a centred ±4-cent wander that fails at ±2 and passes at ±6. An observed range from target −1 to +2.5 cents must fail at ±2 even though its width is under four cents. Reject incomplete sweeps and remeasure changed values. Retain each trial’s note, pass, output, measured range, centre error and failure or acceptance.
- [x] Implement `Calibration::cancel` and run/command identity checks. Prove that cancellation, failure and processing interruption leave an empty active map and digital zero even after a successful prior run. Deliver an old measurement after cancellation, after restart, and twice during a run. Check that none advances the current trial. On success publish one complete table and return to zero pending the next new note. Run `cargo test -p voltmaster-core calibration`.

## Task 4 · Verify through the pitch detector

**Files** — Create `crates/voltmaster-core/tests/calibration_audio.rs` and `docs/validation/m3-calibration.md`.

- [x] Drive at least one complete closed-loop calibration through `Acquisition::begin` and `push` at 48 kHz. Generate mono audio from each trial value with a delayed old pitch, a settling interval and irregular block sizes. Allow acquisition to read only the current command’s settled samples. Check that all and only the selected notes pass. Score the resulting table against the oscillator equation independently.
- [x] Run three reproducible simulator trials with different phases or noise seeds. Record pass counts, worst absolute cents error, between-run differences at every selected point, and representative failure reports. Mark intermediate pitches as interpolated. Run `cargo test --workspace --locked`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo deny --locked check licenses`.
- [ ] Later, after the routing checks, run the same oscillator three times with its physical controls untouched. Try MIDI 36–96 in octave steps at ±2 cents if reachable and stable. Keep any failed run and report the measured range. Cross-check the recorded return independently. The Bitwig calibration controls, performance playback, profile files and Quick Retune belong to the instrument milestone. [Routing record](../../validation/m1-routing.md)
