# Milestone 1 Routing Proof Implementation Plan

> **For agentic workers:** After plan approval, use `superpowers:executing-plans` for native execution or `superpowers:subagent-driven-development` for per-task implementation and review. Track progress with the checkboxes.

**Goal:** Determine whether a Rust CLAP instrument in Bitwig Studio 6.1.7 can receive notes and oscillator audio simultaneously and deliver an unaltered, sustained mono pitch-control signal to a dedicated RME Fireface UFX III output.

**Architecture:** A diagnostic instrument starts at digital zero. Two MIDI key numbers command known DC values so the same Bitwig note clip can exercise the plug-in and a separate gate device. A small embedded editor shows note count, processing-block count, commanded CV and oscillator-return peak. Digital recordings and the direct oscillator return supply the bench evidence.

**Tech Stack:** Rust, Cargo, Clack 0.2.0, egui 0.37.0, egui-baseview 0.9.0, baseview 0.4.2, macOS Cocoa, official CLAP Validator and cargo-deny. Versions are candidates from the design, to be confirmed by the locked build.

**Spec:** [Approved VoltMaster V1 design](../specs/2026-12-01-voltmaster-v1-design.md)

## Global constraints

- One note input, one mono oscillator-return input and one main mono output. Advertise the instrument feature. Bitwig owns all hardware access, gate generation and monitoring.
- Use a dedicated CV output isolated from speakers, headphones, effects and sends. Respect the current route limits. The proposed test excursion is `1/64` of digital full scale.
- Write every output sample, honour event offsets and keep allocation, deallocation, locks, logging and file access off the audio thread.
- MIT distribution, a checked lockfile, dependency and bundled-asset notices. Limit this milestone to the probe, editor and routing evidence. Pitch detection, calibration, profiles, plotting and the standalone application belong to subsequent milestones.
- Use the user’s direct oscillator return and existing interface for hardware checks. Record the real behaviour of Bitwig, including periods when it stops calling the plug-in.

## Review focus

1. A held nonzero CV crosses a block boundary with no new events. Task 1 verifies every sample on both sides.
2. CLAP notes and MIDI messages have distinct note-on semantics. Task 2 tests each advertised dialect at the plug-in entry point.
3. An absent or loud oscillator return could be mistaken for CV or copied to the output. Task 2 tests active processing and Task 4 checks host bypass.
4. Closing an editor or unloading an instance could leave a dangling Cocoa view or affect another instance. Task 3 exercises both lifecycles.
5. Stereo gain, a muted route or misaligned recordings could look like a pitch or timing fault. Task 4 compares exact digital values and timestamps on a common clock.

## Files and checkpoints

| Path to create during execution | Responsibility |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `.gitignore`, `LICENSE` | Minimal workspace, repeatable resolution, build-output exclusions and MIT licence |
| `crates/voltmaster-plugin/Cargo.toml`, `crates/voltmaster-plugin/src/lib.rs` | Build a loadable macOS plug-in and expose its Clack entry, descriptor, ports and process callback |
| `crates/voltmaster-plugin/src/probe.rs` | Diagnostic note-to-level renderer and unit tests |
| `crates/voltmaster-plugin/tests/routing_contract.rs` | Host-side tests of the exported factory and audio/note contract |
| `crates/voltmaster-plugin/src/editor.rs` | Per-instance telemetry, Cocoa parent and egui lifecycle |
| `packaging/macos/Info.plist`, `scripts/bundle-macos.sh` | Produce `target/dist/VoltMaster Routing Probe.clap` |
| `deny.toml`, `THIRD_PARTY_NOTICES.md` | Licence policy and notices for the resolved probe |
| `docs/validation/m1-routing.md` | Exact rig settings, capture instructions, measurements, verdict and unresolved findings |

Start with the brief and design already in this folder. On this Mac the active Rust toolchain is `stable-aarch64-apple-darwin`. `clap-validator` and `cargo-deny` were absent from the planning shell’s PATH. At execution, locate or install the official tools and record their versions. Keep raw captures outside version control and reference them from the report. Each task below is a separate commit checkpoint when working in Git.

### Task 1 · Sample-accurate diagnostic output

**Files:** Workspace manifest, lockfile, ignore file, licence, plug-in manifest, `lib.rs` module declaration and `probe.rs`.

**Interface:** `Probe::default()` starts at zero. `Probe::render(&mut self, output: &mut [f32], note_ons: impl Iterator<Item = (usize, u8)>)` consumes ordered in-block offsets and MIDI keys. Expose the current `level() -> f32`, cumulative `note_count() -> u64`, and `reset(&mut self)` to the adapter. Keep the probe in the plug-in crate for this milestone.

- [x] Create the minimum Cargo files to run a unit test. Write `timed_steps_fill_and_hold` with eight sentinel-filled output frames. Run `cargo test -p voltmaster-plugin timed_steps_fill_and_hold` and observe failure for the missing renderer or wrong samples.

  ```rust
  let q = 1.0_f32 / 64.0;
  let mut output = [f32::NAN; 8];
  Probe::default().render(&mut output, [(2, 72), (6, 60)].into_iter());
  assert_eq!(output, [0., 0., q, q, q, q, 0., 0.]);
  ```

- [x] Add `last_frame_carries_into_next_block`: key 72 on the last frame, then a different-size event-free block. Assert that every subsequent sample equals `q`. Exercise same-offset notes in order, unrelated keys, empty blocks and reset. Assert key 60 selects zero, other keys leave the level alone, and all note-ons count.
- [x] Implement the renderer using fills between successive offsets. Note-offs keep the current level. Reset clears note count and level. The diagnostic excursion exists only in this separately identified routing probe.
- [x] Run `cargo test -p voltmaster-plugin --lib`. All renderer tests pass. Checkpoint: `feat: add bounded sample-accurate routing probe`.

### Task 2 · CLAP instrument, bundle and automated routing contract

**Files:** Plug-in manifest, `lib.rs`, `routing_contract.rs`, lockfile, plist, bundling script, `deny.toml` and notices.

**Interface:** Export `clap_entry` with one descriptor, ID `org.voltmaster.routing-probe`, name `VoltMaster Routing Probe`. Advertise CLAP notes and MIDI 1 on one input; one mono audio input named `Oscillator Return` with the main flag clear, one main mono output named `Pitch CV`, and no in-place pair. Support 32-bit audio. Build the Rust crate as `cdylib` and `rlib` so host-side tests can exercise the same factory.

- [x] Write the host-side test `instrument_ports_and_event_offsets` using Clack’s host API as a dev dependency. Enumerate the descriptor and assert the above counts, flags, channel widths and dialects. Activate with a 48 kHz test rate. In separate runs, send a CLAP note-on and MIDI note-on for key 72 at frame 3 of 8. Assert `[0., 0., 0., q, q, q, q, q]`. Run `cargo test -p voltmaster-plugin --test routing_contract` and observe the contract failure.
- [x] Add `oscillator_return_never_reaches_cv`. Supply a mono return peaking at 0.75 while commanding zero, then while holding `q`. Assert the two output levels throughout both blocks. Exercise silent input, missing input data where supported, a note-off, MIDI note-on with zero velocity (release), and explicit CLAP note-on with zero velocity (note-on). From digital zero, a zero-velocity key 72 must produce zero for MIDI and `q` for explicit CLAP note-on. Confirm deactivation/reactivation starts the probe at zero.
- [x] Implement port enumeration, factory and callback. Decode supported note-ons without buffering them on the heap. Request continued processing while a DC level must be sustained. Validate incoming buffers before using them. In the host-side test, prebuild event and buffer storage and count allocations and deallocations on the test thread only around the warmed process call. Expect zero for both counts, then rerun with Task 3 telemetry enabled. [CLAP audio ports](https://github.com/free-audio/clap/blob/main/include/clap/ext/audio-ports.h) · [CLAP events](https://github.com/free-audio/clap/blob/main/include/clap/events.h)
- [x] Implement `sh scripts/bundle-macos.sh` to run the locked release build, create the named bundle under `target/dist`, install its executable under `Contents/MacOS` with a matching plist, stage notices under `Contents/Resources` and ad-hoc sign the assembled local bundle. Keep building separate from installing into the user’s CLAP directory.
- [x] Pin the compatible Clack crates and resolve the lockfile. Configure licence checks for the macOS target, review dependencies and include required notices. Run `cargo test --workspace --locked`, `cargo deny check licenses`, `sh scripts/bundle-macos.sh` and `clap-validator validate "target/dist/VoltMaster Routing Probe.clap"`. Expect passing tests, an accepted licence graph, a loadable instrument and zero validator failures. Record skipped validator checks separately. Checkpoint: `feat: expose and validate mono CLAP routing`. [Official validator](https://github.com/free-audio/clap-validator)

### Task 3 · Embedded editor and instance lifetime

**Files:** `editor.rs`, `lib.rs`, plug-in manifest, lockfile, notices and routing contract tests.

**Interface:** Give each plug-in instance a `ProbeTelemetry` with a main-thread `snapshot() -> ProbeSnapshot` returning note count, processed-block count, commanded CV and return peak. Use preallocated atomics for these independent readings. The CLAP GUI extension owns the embedded editor on the main thread.

- [x] Write a crate-local adapter test, `telemetry_is_instance_local`, with access to each instance’s snapshot. Render two blocks on instance A with one key 72 and a return peaking at 0.75. On instance B render one silent block with no notes. Assert A reports `(1, 2, q, 0.75)` and B reports `(0, 1, 0.0, 0.0)` in the interface field order. Drop B and render a silent block on A. Assert `(1, 3, q, 0.0)`. Run `cargo test -p voltmaster-plugin telemetry_is_instance_local` and observe failure before adding telemetry publication and the snapshot.
- [x] Implement the snapshot and a single small egui view displaying those four readings. Add Clack’s Cocoa GUI integration and open the egui-baseview child against the host’s parent view. Support create, parent, show, hide and destroy. Keep editor reads independent of the audio callback and drop native resources on the main thread. Check the pinned bridge’s OpenGL default on this Mac; record any build or embedding incompatibility before switching backends. [CLAP GUI lifecycle](https://github.com/free-audio/clap/blob/main/include/clap/ext/gui.h)
- [x] Add GUI extension checks for supported embedded Cocoa API and repeated create/destroy with a real parent where one is supplied. Run the locked workspace tests, licence check, release bundling script and validator again with GUI dependencies enabled. Inspect duplicate dependency versions with `cargo tree -d`; verify a single egui type version across the bridge and editor. Record the resolved versions and bundled font/native notices. Checkpoint: `feat: embed routing diagnostics in the CLAP editor`.

### Task 4 · Bitwig and UFX III bench session

On 2 December 2026 the software checks passed and Bitwig indexed the installed probe. Live host and physical measurements are pending. [Routing evidence and bench clip](../../validation/m1-routing.md)

**File:** `docs/validation/m1-routing.md`. Its table columns are test, routing/tap, commanded value or event, observation, evidence location and verdict. Use **Pass**, **Fail** or **Unmeasured**. Enter settings and raw results during the real session.

- [ ] Install only the built probe in the user CLAP location, rescan and load it in Bitwig 6.1.7. Record build ID, CPU architecture, sample rate, buffer size, Bitwig hosting/suspension settings, RME channel names, reference level, TotalMix faders, pan and processing. Confirm the track feeds only its dedicated mono pitch output before sending test notes. Use the existing HW CV Instrument selections to identify the channels. [CLAP installation paths](https://github.com/free-audio/clap/blob/main/include/clap/entry.h)
- [ ] Patch the oscillator directly to the RME return. Try the physical input in the plug-in’s return chooser, then try a dedicated input track. Record each result and the configuration that works. With stable oscillator audio, send keys 60, 72, 60 with a two-second hold at each level. Verify note count, continuing callbacks, return peak and commanded level together. Record the returning oscillator separately. Measure several groups of cycles on each settled plateau. Verify the high step is distinguishable from the observed pitch wander and that the final plateau returns to the first within that wander and measurement resolution. Report the return difference as `1200 × log2(f_last / f_first)`. The V1 calibration tolerance is a later test.
- [ ] In a separate run if needed, record the hardware-output submix through TotalMix digital loopback. Export at session rate with unity gain, no processing, dither or normalisation. For signed 24-bit PCM the stable expected codes are **0 and +131072** for steps of 0 and 1/64. Check polarity, channel assignment, plateau min/max and both transitions. Record the exact tap and any discrepancy. Restore the oscillator input for subsequent tests. Physical voltage is outside this measurement. [RME loopback, §27.6](https://rme-audio.de/downloads/fface_ufx3_e.pdf#page=86)
- [ ] Feed the same note clip to the separate Bitwig gate device. On a shared clock, record the pitch and gate output taps with a common recording start and identical recording-offset settings. For several note-ons that change pitch, identify each edge at its first midpoint crossing between settled values. Report the signed sample difference `gate edge − pitch edge` and convert to milliseconds at the session rate. Positive means gate follows pitch. Record the direct oscillator return for the audible settling observation and identify the input path latency included. Leave compensation for a decision based on these measurements.
- [ ] Hold the nonzero test level and exercise note release, transport stop/start, mute/unmute, solo/unsolo, bypass/enable and suspension/resume individually. Capture with an independent running recorder/tap if stopping the transport would stop the capture. For bypass, first check for return-audio passthrough on an isolated digital route. Compare the captured output with the commanded level and callback counter. Record any substitution of zero, stale hold, return-audio leakage or restart transient.
- [ ] Open and close the editor ten times with notes and return audio running. Then create a second instance on an isolated route, close/delete it and verify that the first instance continues processing and reopens. Record failures, recovery and the result after project reopen. Run the validator against the same installed bundle and attach its summary.
- [ ] Mark the milestone **Pass** only with an instrument receiving notes and return audio simultaneously, the intended mono DC levels preserved on the identified digital path, a repeatable oscillator response, a working editor lifecycle and documented host-state and gate-timing results. A bench item without a capture or direct observation stays **Unmeasured**. Record the failing configuration and discuss alternatives before changing the architecture if the route is unusable or bypass leaks audio onto CV. Checkpoint: `docs: record Bitwig and UFX III routing proof`.
