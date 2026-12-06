# VoltMaster Note FX and Listener implementation plan

> **For agentic workers** — Use `superpowers:executing-plans` for the established native execution workflow, with an independent review. Track the steps below after design and plan approval.

**Goal** — Calibrate an external oscillator on one Bitwig instrument track, remove the Listener, reopen the project and play corrected notes and bends.

**Architecture** — VoltMaster Note FX sends note events to HW CV Instrument in Manual mode at Octave Range 10. VoltMaster Listener measures the native device’s audio return. Per-instance workers communicate over a local socket. The main owns the musical-pitch correction curve and its persistence.

**Tech stack** — Apple Silicon macOS, Bitwig Studio 6.1.10, Rust 2024, locked Clack 0.2.0, egui 0.37.0, egui-baseview 0.9.0, baseview 0.4.2 and rustfft 6.4.1.

**Spec** — [Two-plug-in design for review](../specs/2026-12-04-voltmaster-note-effect-and-listener-design.md). This is a proposed execution plan. The first deliverable is a software-only Bitwig feasibility result. The release verdict requires an independent measurement on the rig.

**Delivery order** — Tasks 1–2 answer whether the forward note path works and the correct Listener can be identified with the modular disconnected. At the first opportunity, repeat the held bend and a short smooth ramp through the actual HW CV Instrument and AJH. Offline Tasks 3–6 can proceed while the rig is unavailable. Task 7 delivers the playable pair. Task 8 establishes whether it earns a repeatability claim on this oscillator.

## Global constraints

- One monophonic pitch/gate path. The musician selects hardware ports in HW CV Instrument. The two plug-ins operate in musical pitch and audio. Calibration requires neither manual VCO tuning nor digital Min/Max controls.
- MIDI keys 0–127, MIDI 69 at 440 Hz, integer grid step dividing the span, user tolerance and pass limit. Proposed defaults are 36–96 by 12, ±2 cents and eight held passes. Support the current 44.1, 48 and 96 kHz measurement rates.
- A complete verified curve is the unit of publication. Failed and cancelled runs clear the active map. Listener removal after success permits normal playback. Require measured native pitch/gate reset behaviour as specified in the design.
- The audio thread uses preallocated bounded storage. Perform FFTs, solver work, discovery, IPC, locks, file access and reclamation off that thread. Check the MIT distribution policy against the locked graph. Ship under distinct product IDs and keep legacy projects loadable.

## Review focus

| Case most likely to mislead a musician | Test owner |
| --- | --- |
| A duplicated track, identically named project or moved listener supplies a plausible reading for the wrong oscillator. | Task 2 pairs two live processes per track and deliberately changes their locations. |
| Variable return delay, unrelated sample clocks or a dropped buffer assigns a valid Hz reading to the wrong command. | Task 4 injects these independently during the sweep and held trials. |
| A bend is applied twice, retriggers the gate, or inherits the previous occupant’s MPE channel state. | Task 6 checks outgoing identities, offsets, pitch trajectories and gate edges. |
| A failed run seems quiet while the hardware holds nonzero pitch, or recall revives a partial table. | Tasks 1, 7 and 8 check native buses and saved state independently. |
| A centred but unstable C2 passes because its median is on target, or intermediate sweep samples appear as verified notes. | Task 5 replays the observed range and checks the exact verification grid. |

## File map

| Files | Work |
| --- | --- |
| New `crates/voltmaster-note-fx/` and `crates/voltmaster-listener/` | CLAP adapters with separate ports, factories and identities. Main owns note output, state and editor. Listener owns audio pass-through, measurement and link status. |
| New `crates/voltmaster-link/src/{lib,location,ipc}.rs` | Shared protocol, location matching, exclusive connections and worker-side local transport. |
| New `crates/voltmaster-core/src/{correction,discovery,note_playback}.rs` and `src/calibration/note_solver.rs` | Command-pitch units, sweep alignment and inversion, held-note refinement, expressive note output. Reuse the existing validated grid, pitch detector, acquisition and numerical methods. |
| Existing `Cargo.toml`, `Cargo.lock`, `scripts/bundle-macos.sh`, `packaging/macos/`, `THIRD_PARTY_NOTICES.md` | Add the two products and distribution checks. The original direct-CV instrument’s state reader and IDs remain available to its callers. |
| Existing `crates/voltmaster-instrument/tests/support/mod.rs`, `tests/macos/cocoa-lifecycle.m` and `docs/validation/` | Reuse host and Cocoa harness patterns. New measured results belong in `docs/validation/note-fx-listener.md` when the tests run. |
| New `crates/voltmaster-note-fx/src/views.rs` and `examples/simulated_editor.rs` within that crate | Shared egui Performance and Calibration views. The eframe development runner supplies simulated data and opens no audio hardware. |

## Task 1 · Establish what Bitwig actually routes

**Files** — Add workspace manifests and minimal adapters in `crates/voltmaster-note-fx/src/lib.rs` and `crates/voltmaster-listener/src/lib.rs`, bundle modes `note-fx` and `listener`, and `crates/voltmaster-note-fx/tests/host_ports.rs`. Register separate note-effect and audio-effect descriptors.

- [ ] Write the failing exported-factory test first. Expect `org.voltmaster.note-fx` to offer note input/output and to emit a +0.5 semitone expression on a held identity at the specified sample. Expect `org.voltmaster.listener` to offer audio in/out, forward each sample at unity and accept note events for timing where Bitwig forwards them. For each advertised buffer format check mono, right-only stereo and opposite-polarity stereo with `assert_eq!(output, input)`.
- [ ] Run `cargo test -p voltmaster-note-fx --test host_ports` and capture the failure. Implement the smallest two endpoints and a readout of received note, pitch, location and sample count. For `clap.project-location/2`, implement the plug-in’s host-called `set` on the main thread. Copy the supplied path before returning. If the locked Clack wrapper lacks the draft extension, limit the C ABI adapter to this boundary.
- [ ] Repeat the test. Stage `VoltMaster Note FX.clap` and `VoltMaster Listener.clap` in `target/dist` with their own plists and verify both IDs. Make these probes available to Bitwig alongside the existing `VoltMaster.clap`. In a scratch instrument track put the main before a stock sine instrument and the Listener immediately after it. At MIDI 69, measure 440 Hz and about 452.893 Hz at +50 cents, within one cent on a settled digital sine. Verify a single held note and audible pass-through. Record the actual location paths, negotiated ports and events reaching the Listener.
- [ ] Exercise HW CV Instrument itself in Manual/10 on a software loopback if available. Capture pitch and gate separately. Test the full expression range of a held carrier for the 36–99 sweep, same-offset note-on and tuning, a held bend, normal release, and cancellation with a zero-pitch park. Capture C down, E down, E up, C up directly into the native device as the articulation baseline. A stock instrument establishes only the software note path. Carry unmeasured native outputs to the rig test. If fractional tuning is stripped, the carrier clips part of the range, or a carrier change introduces a gate edge, record the limit and resolve the encoding before building on it.

## Task 2 · Pair the right workers across hosted processes

**Files** — Create `crates/voltmaster-link/src/{lib,location,ipc}.rs` and `crates/voltmaster-link/tests/process_pairing.rs`. Wire the adapters to the worker endpoints.

- [ ] Define `LiveId([u8; 16])`, `RunId([u8; 16])`, `TrialKey { run: RunId, sequence: u32 }` and `match_listener(main: &LocatedInstance, live: &[LocatedInstance]) -> Match`. Outcomes distinguish a unique eligible downstream peer, manual confirmation required and a known incompatible location. Use the host evidence from Task 1 to identify a live project and serial branch. Opaque project/track IDs are usable only after checking their uniqueness across live projects and copies.
- [ ] Write red tests with two same-named tracks and two projects, nested branches, simultaneous claims, a duplicated preset and a moved Listener. Two processes reporting 220 and 330 Hz must deliver only to their respective mains. Unknown location requires fresh confirmation per calibration or retune. Reject a known wrong location, regenerate a colliding code, discard a late result and confirm that removing one Listener stops only its run. Move a manually linked Listener without an identity change. The next run must request a new confirmation, and the current run must reject trials lacking proof of their command on the return.
- [ ] Run `cargo test -p voltmaster-link --test process_pairing`. Implement a user-private local rendezvous, per-Listener Unix socket, fresh IDs on creation and exclusive claim/acknowledgement. Use length-bounded versioned frames for hello, claim/release, arm, reading/error and cancel. Include both live IDs, run and sequence in calibration responses. Provide separate subscribe, live-reading and unsubscribe frames with a listening session, a target sequence and expiry. Expire stale offers/endpoints, abort a run on disconnect and keep live IDs out of serialized state. Bound every wait and queue.
- [ ] Re-run the tests and repeat the 220/330 Hz check in Bitwig’s **Individually** hosting mode. Duplicate, move, remove and reopen instances. Record whether automatic pairing is justified and demonstrate **Link this Listener** when location is ambiguous. Tasks 1–2 together form the first no-hardware milestone.

## Task 3 · Represent note commands and interpolation

**Files** — Add `crates/voltmaster-core/src/correction.rs`, export it from `src/lib.rs` and add `crates/voltmaster-core/tests/note_curve.rs`.

- [ ] Define `CommandPitch::new(semitones: f64) -> Result<Self, CalibrationConfigError>`, `CommandRange` and a `CorrectionCurve` indexed by the existing `CalibrationGrid`. Expose `CorrectionCurve::from_knots(grid: CalibrationGrid, commands: &[CommandPitch], limits: CommandRange) -> Result<Self, CalibrationConfigError>` and `command_for(&self, target: MusicalPitch) -> CommandPitch`. Intersect the continuous interval supported by the native encoding with 0–127. The musician has no electrical limit settings to configure.
- [ ] Write a red test with keys 48, 60, 72 and commands 47.25, 60.00, 72.50. Assert exact knots, 53.625 at target 54 and endpoint clamping outside 48–72. Reject missing, reversed, repeated, nonfinite and unrepresentable commands. Verify that legacy `DigitalOutput` state cannot be interpreted as this type.
- [ ] Run `cargo test -p voltmaster-core --test note_curve`, implement piecewise linear interpolation in semitones and repeat the test. Run existing `cargo test -p voltmaster-core --test performance` to protect legacy playback.

## Task 4 · Align a continuous discovery sweep with returned pitch

**Files** — Add `crates/voltmaster-core/src/discovery.rs`, `crates/voltmaster-core/tests/note_discovery.rs`, `crates/voltmaster-listener/src/measurement.rs` and `crates/voltmaster-note-fx/src/calibration.rs`.

- [ ] Define `SweepObservation` with Listener frame interval, Hz estimate, range and quality. `SweepTrace` carries actually emitted commands, corresponding observations and timing anchors from one run. Expose `fit_seed(trace: &SweepTrace, grid: CalibrationGrid, limits: CommandRange) -> Result<Vec<CommandPitch>, DiscoveryFailure>`. Test a smooth rising command, 53 ms synthetic return lag, unrelated frame origins, nonuniform block sizes, noisy IPC, a dropped block and a changed sample rate. Require a monotone seed covering the endpoints or a classified failure. Assert zero verified knots from ramp data.
- [ ] Run `cargo test -p voltmaster-core --test note_discovery` and capture the failure. Use the timestamp source established by Task 1. Fit delay using observable changes and stable end holds, and attach each accepted reading at its effective window time. Accept a seed only when timing uncertainty times local pitch speed is within the provisional 25-cent discovery budget. Use a five-minute attempt deadline including low-note search and halve the rate on one retry for timing uncertainty. Test expiry and the supported rates of 44.1, 48 and 96 kHz.
- [ ] Search smoothly for the low note and ramp up under a held gate. Extend either edge in spans of at most 12 command semitones while reliable returns approach the target, stopping at the hard command limits. Test a VCO tuned seven semitones sharp on a 36–99 grid. At unit slope the request must reach command 29 for sounding note 36. Test an endpoint outside the hard interval and distinguish measured lack of reach from silence or timeout. A seven-semitone grid only changes the later held verification notes.
- [ ] For held trials, wait for actual emission, discard buffered frames and start fresh `Acquisition::begin` on the Listener clock after route delay and settling. Pin one clean analysis channel per trial and reacquire on a change. For manual links without dependable move notification, bind each sweep or trial to its distinctive, run-specific timed bends. Return to the commanded pitch and settle before measuring. Test a moved Listener hearing a plausible frequency without the bends, two simultaneous similar sweeps, old buffered audio, overflow and a right-only return. Require `cargo test -p voltmaster-core --test note_discovery` and `cargo test -p voltmaster-listener` to pass.

## Task 5 · Verify the grid and report a truthful result

**Files** — Add `crates/voltmaster-core/src/calibration/note_solver.rs`, expose it in `src/calibration.rs`, add `crates/voltmaster-core/tests/note_calibration.rs` and connect the two workers.

- [ ] Write closed-loop tests for `p(q) = 60 + 0.954 × (q − 60)` and for added offset and mild monotone curvature, where `q` is the command in semitones. Check convergence at all ten keys of 36–99 by 7 within ±2 cents. Check an interpolated target halfway between two verified keys. Test silence, octave ambiguity, plateau, wrong pairing, no progress, exhausted passes and cancellation. The C2 example with centre −0.12 and excursions −1.45 to +9.29 cents must fail at ±2.
- [ ] Run `cargo test -p voltmaster-core --test note_calibration`. Starting from the discovery seed, reuse the solver’s robust slope, bracketed correction and stability logic where units permit. The main maps each link `TrialKey` to one outstanding solver trial. Keep the core independent of IPC. Require all selected points within tolerance on the same complete held pass and cap each trial at 30 seconds. Recalibrate may reuse a previous curve across its overlap and discover any missing coverage before verifying.
- [ ] Return a complete curve or a classified failure with per-note evidence. Keep discovery, held passes and interpolated notes distinct in the report. Cancel/link loss clears the active curve and ends owned notes. Run the new tests plus `cargo test -p voltmaster-core --test calibration_audio`. Check independent Hz against the synthetic oscillator’s known law.

## Task 6 · Perform bends and monophonic MPE pitch

**Files** — Add `crates/voltmaster-core/src/note_playback.rs`, `crates/voltmaster-note-fx/src/events.rs` and `crates/voltmaster-note-fx/tests/expressive_notes.rs`.

- [ ] In a Clack host, log output event offsets, identities and semitones for a held C bending through C♯ to D on a curved map. Assert that each target uses `command_for`, that each bend is applied once and that pitch updates use the sounding key. Test an upper-end bend, a pre-bent wheel, separately bent overlapping notes, repeated keys, reused MPE channels, last-note release and panic. Send pressure/timbre/depth with no pitch change and assert the commanded pitch stays constant. Render the sequence in 1-, 17- and 128-frame blocks.
- [ ] Run `cargo test -p voltmaster-note-fx --test expressive_notes`. Retain incoming note identities and the current pitch of inactive held notes. Encode output tuning as corrected command minus outgoing key. Negotiate a single outgoing note dialect according to the Task 1 result. Decode raw MIDI bend sensitivity (RPN 0), MPE zone configuration and member/zone bends where the host sends raw events. Simulate a ±48 semitone member range with a half-scale wheel and a distinct zone bend. Also exercise resolved CLAP per-note tuning independently.
- [ ] Verify exact event ordering and ownership of Note Off, Choke and End. For C down, E down, E up, C up, verify C–E–C then a held tail pitch. Compare gate-edge counts and sample offsets to the direct native recording from Task 1 after aligning common route latency. A bend on one held note adds zero gate edges. Reserve space for releases, handle a rejected output event and suspend/resume, and reject stale identities at a table swap. Trace real-time allocations/deallocations as in the existing host harness.

## Task 7 · Make the playable pair reviewable in Bitwig

**Files** — Add `crates/voltmaster-note-fx/src/{editor,views,state}.rs`, its `examples/simulated_editor.rs`, `crates/voltmaster-listener/src/editor.rs` and `crates/voltmaster-note-fx/tests/paired_recall.rs`. Build on the existing Cocoa, bundle and state-validation patterns.

- [ ] Drive new tests through CLAP save/load. A completed curve on the main must play after removing the Listener and opening the project again. Save during a run, corrupt a payload, import direct-CV state, change route assumptions and recall two instances independently. Active links never survive a save or duplication. A failed/cancelled run reports the reason, clears the old table and suppresses further notes. A new successful table waits for a fresh note.
- [ ] Run `cargo test -p voltmaster-note-fx --test paired_recall`. Implement versioned unit-tagged state with bounded lengths, complete knot evidence and atomic validation/publication. Performance shows profile, note, target Hz, reliable measured Hz, cents error, status and Quick Retune. Exercise a target change while a late reading is in flight, silence, signal expiry and Listener removal. Each clears stale Hz and error, and playback continues. The live message type cannot satisfy a calibration trial.
- [ ] In Calibration view expose Calibrate/Recalibrate/Cancel, valid-grid controls, tolerance, pass limit, pairing, return level, sweep coverage and pass-by-pass observed error with the tolerance band. Test that Calibrate starts on a silent track with a valid grid and a linked Listener. If linking is needed, show the reason and link action beside the control. Open and close each editor during a run. Package the **two installable calibration and playback plug-ins** for the first real calibration check. For offline UI review, run the shared views using `cargo run -p voltmaster-note-fx --example simulated_editor`. Check the eframe version against the shared egui stack and the licence policy.
- [ ] Finish V1 profile and Quick Retune coverage in the same test suite. Explicit save atomically replaces the selected file, browse/load restores it, and a failed run leaves named files available. Quick Retune measures just the midpoint-nearest knot (lower on a tie), verifies its offset and preserves the full grid or fails. Label historical knots separately. Verify that main and Listener retain their distinct IDs alongside the legacy instrument and routing probe.

## Task 8 · Verify the release and the physical instrument

- [ ] Run `cargo test --workspace --locked`, `cargo test -p voltmaster-core --release --locked --test pitch full_matrix -- --ignored --exact`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo deny --locked check licenses`. Validate both new bundled paths with `clap-validator validate`, check signing/plists/notices and run the Cocoa lifecycle harness. Record skips and failures.
- [ ] In Bitwig capture a successful software-oscillator calibration, duplicate the track, keep the original playing and recalibrate the duplicate. Save, close and reopen. Compare both audio returns and note/gate events with the expectations from Tasks 2 and 6.
- [ ] On the dedicated RME/AJH route, record compatible gain, Manual root/range and patch, then capture three consecutive calibrations from scratch. Retain the direct oscillator audio and trial times. Score settled windows with an independent offline frequency reference, log both pitch extremes and the largest between-run centre difference, and compare with the plug-in’s report. All three runs must pass the same selected grid and tolerance. Compare sweep timing, bends, overlap and the fader’s effect on pitch and monitoring. Exercise failure, cancellation, bypass, transport stop, suspension, ordinary note release and Listener removal after success.
- [ ] For failure/cancel, capture the pitch and gate outputs separately. Look for final digital zero and an inactive gate without an extra pulse. Identify any physical DC test, its resolution and its signal path. A silent oscillator return or an AC-coupled monitoring input cannot establish DC zero. Record exactly which behaviour is measurable. Bring any observed conflict with the prior zero-output requirement back for a product decision. Preserve a usable named file for recall.
- [ ] Complete `docs/validation/note-fx-listener.md` with separate results for offline code, Bitwig routing and measured hardware. Remove the Listener from a calibrated track, save and reopen the same project, then play the AJH from MIDI. In a fresh project, browse to the named profile on the same patch and repeat. These checks and the three recorded runs establish the physical result. Use independently reviewable commits per completed task when working in a Git checkout.

## Reference cases for the test harness

The names below identify proposed tests. Quantities with a `_hz` suffix are frequencies. Gate edges use sample offsets after alignment to the native reference recording.

| Rust test name | Assertions on the fixture result |
| --- | --- |
| `held_a4_plus_fifty_cents` | `assert_eq!(note_ons, 1)` and `assert!((1200.0 * (bent_hz / base_hz).log2() - 50.0).abs() <= 1.0)` |
| `isolated_mains_reject_each_others_trial` | `assert_eq!(accepted_hz_by_main, [220.0, 330.0])` and `assert_eq!(accepted_after_peer_swap, 0)` |
| `midpoint_uses_command_semitones` | `assert_eq!(command_at_54, 53.625)` and `assert_eq!(command_below_48, 47.25)` |
| `sharp_vco_is_found_below_the_selected_low_note` | For a noiseless unit-slope fixture, `assert!((low_seed - 29.0).abs() <= 0.25)` and `assert_eq!(verified_knots_after_discovery, 0)` |
| `unstable_c2_never_activates_a_curve` | For the recorded pitch extremes at ±2 cents, `assert!(active_curve.is_none())` and `assert!(report.contains_unstable_note(36))` |
| `overlap_and_bend_keep_native_articulation` | `assert_eq!(sounding_keys, [60, 64, 60])`, `assert_eq!(overlap_gate_edges, native_gate_edges)` and `assert_eq!(extra_bend_gate_edges, 0)` |
| `removing_listener_clears_reading_and_preserves_curve` | `assert!(live_hz.is_none())` and `assert_eq!(commands_after_reopen, commands_before_removal)` |

## Approved follow-up implementation, 5 December

1. Add edge-continuation tests for both ends, fractional pitches, asymmetric slopes and command limits. Update previous calibrated-range clamp assertions to the user-approved behavior. Run them against the existing implementation to establish the regression.
2. Retain the command bounds in `CorrectionCurve`, and extrapolate from the nearest interval outside the verified grid. Publish the verified grid bounds alongside the audio map so fractional playback can extrapolate the correct segment before applying the hard command limits.
3. Exercise restored profile playback across each edge using the exported CLAP event path, retaining note identities, pitch expression timing and release behavior. Mark out-of-grid targets as estimated in Performance.
4. Run relevant core, state, playback and socket tests, formatting, Clippy, signed packaging and CLAP validation. Install both updated devices for a subsequent Bitwig reload and record host/hardware checks still pending.
