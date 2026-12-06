# First Bitwig calibration build implementation plan

> **For agentic workers** — Use `superpowers:executing-plans` for native implementation with one independent review. Track each step below.

**Goal** — Produce an Apple Silicon `VoltMaster.clap` that the musician can insert in Bitwig, calibrate from a mono oscillator return, and play from notes. Keep the existing routing probe available for comparison.

**Architecture** — A new CLAP instrument delegates acquisition and calibration to the verified Rust core. The audio callback writes one mono pitch output and timestamps return samples. A worker owns the solver and publishes complete results. The editor can be opened and closed while either path runs. [Approved V1 design](../specs/2026-12-01-voltmaster-v1-design.md) · [Measured calibration behaviour](../../validation/m3-calibration.md)

**Tech stack** — Use the existing locked Rust, Clack, egui and Cocoa bridge versions. The acceptance host for unattended development is the project's Clack host harness. The plan targeted Bitwig 6.1.7 on macOS. The installed host used for the release check was Bitwig 6.1.10.

## Global constraints

- Ship separate bundles with distinct CLAP IDs. The instrument is named **VoltMaster** with ID `org.voltmaster.instrument`. Existing probe projects continue to resolve `org.voltmaster.routing-probe`.
- The instrument has one note input, one mono oscillator-return input and one mono pitch-CV output. Bitwig handles hardware routing, monitoring and gate. The initial output is zero.
- Use the instance’s explicitly configured output limits. The bench work establishes the route default and settling time for the Fireface. Synthetic settings belong only to the test host.
- Keep allocation, deallocation, locks, file access, FFT and optimisation off the audio thread. Publish completed tables on block boundaries. Scope this build to calibration, playing the result and embedded project recall. Named profile files, Quick Retune and the standalone editor have subsequent V1 work.

## Review focus

1. A measurement could begin before the first sample of a changed CV reaches the output.
2. An audio gap, a cancelled run or a restored project could admit an old measurement.
3. A return, default bus layout or bypass could put oscillator audio on the pitch output.
4. A held note, new table or editor close could produce an unexpected output transition.
5. An updated bundle could duplicate the routing probe’s identity or restore a table outside the current output limits.

## Task 1 · Play a calibrated table

**Files** — Add `crates/voltmaster-core/src/performance.rs` and `tests/performance.rs` in that crate. Export the renderer from `src/lib.rs`.

- [x] Write sample-by-sample tests for overlapping notes, repeated keys with different CLAP IDs, last-note priority, release tails, endpoint clamping and pitch bend. Check that a fresh, failed or cancelled instance emits zero. Check that a newly published table waits for the next new note. Repeat the same timestamped sequence with blocks of 1, 17 and 128 samples.
- [x] Implement the bounded note state and renderer. Translate MIDI bend (default ±2 semitones) and CLAP tuning expression in musical semitones. Preserve event order at equal offsets. Drop performance events while a calibration run owns the output. Run `cargo test -p voltmaster-core --test performance --locked`.

## Task 2 · Drive the real solver from a CLAP host

**Files** — Register `crates/voltmaster-instrument` in `Cargo.toml`. Add its manifest, `src/lib.rs`, `src/worker.rs` and `tests/closed_loop.rs`.

- [x] Build an integration fixture around the exported CLAP entry. Discover its descriptor and ports, start a calibration through the same controller used by the editor, and feed its actual output back through the simulated oscillator as mono audio. Assert grid membership, tolerance, publication of one complete table and the samples emitted for a subsequent note.
- [x] Create the worker and allocate bounded buffers during activation. The audio callback acknowledges each trial ID and the exact frame at which its output started. Begin acquisition from that frame with the configured discard interval and deadline. A full buffer marks a gap. Cover missing input, delayed acknowledgements, irregular blocks, suspension, cancellation and a late reply from an old worker. Count allocations and deallocations in the process callback. Run `cargo test -p voltmaster-instrument --test closed_loop --locked`.

## Task 3 · Add Bitwig controls and recall

**Files** — Add instrument `src/editor.rs`, `src/state.rs` and `tests/recall.rs`. Share the existing Cocoa child-view lifecycle where both editors use it. Exercise it with `tests/macos/cocoa-lifecycle.m`.

- [x] Provide low note, high note and step controls that offer valid grids, tolerance, pass limit and route limits. Add **Calibrate**, **Recalibrate** and **Cancel**. Show return level, current pass and note, measured error and observed range. Plot each pass’s error in cents against the tolerance band as the readings arrive. Show per-note results and the cause of a failed run. Confirm that closing the window while calibrating leaves the worker active.
- [x] Test versioned CLAP project state. Recall an increasing table, measurements and settings at idle. Saving during a run restores an uncalibrated instance. Reject corrupt state or a table outside the intersection of stored and configured route limits. Restore a valid project at zero pending a new note. Run `cargo test -p voltmaster-instrument --locked`.

## Task 4 · Package and test discovery

**Files** — Extend `scripts/bundle-macos.sh` and add `packaging/macos/VoltMaster-Info.plist` and `docs/validation/m4-bitwig-build.md`.

- [x] Build `target/dist/VoltMaster.clap` with its own executable and bundle identifier. Include the project and dependency notices. Exercise the existing probe build and its contract tests. Run the workspace tests, formatting, Clippy, licence check, plist validation, strict code-signature check and official CLAP validator on the actual instrument bundle.
- [x] Install the verified instrument in the user's CLAP folder alongside the probe. Check the Bitwig index or device browser for **VoltMaster**. Record loading and editor behaviour separately from the hardware verdict. [Build evidence](../../validation/m4-bitwig-build.md)
- [ ] At the rig, verify the dedicated mono output and direct return, then record three runs on the unchanged oscillator as specified in the calibration plan. [Bench record](../../validation/m1-routing.md)
