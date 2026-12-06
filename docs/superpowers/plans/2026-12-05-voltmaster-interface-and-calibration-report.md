# Voltmaster interface and calibration report implementation plan

> For agentic workers, use superpowers:executing-plans for native implementation task by task, followed by an independent code review.

**Goal**

Deliver the approved single-page Voltmaster interface, main-side Listener connection and three measured summaries with traffic lights, published under vendor wintoid.

**Architecture**

Extend the existing worker-owned pairing and validated calibration evidence. Calculate summaries outside the audio callback, and use the current egui/Cocoa editor and signed macOS packaging. Preserve CLAP identities, musical state formats and installed bundle paths.

**Tech stack**

Rust, Clack 0.2.0, egui 0.37.0, egui-baseview 0.9.0, baseview 0.4.2, Unix-domain sockets and the existing macOS bundle scripts.

**Spec**

`docs/superpowers/specs/2026-12-05-voltmaster-interface-and-calibration-report-design.md`, approved by the user, with their subsequent vendor choice.

## Global constraints

- Display names are **Voltmaster** and **Voltmaster Listener**. Vendor is **wintoid**.
- Tuning-offset lights use absolute magnitude, green through 5 cents, orange above 5 through 50 cents, red above 50 cents.
- Tracking-irregularity lights are green through 2 cents, orange above 2 through 10 cents, red above 10 cents.
- Final-accuracy lights are green through 80% of selected tolerance, orange above 80% through 100%, red above tolerance.
- Calibration acceptance still requires both measured extremes of every selected note inside tolerance on one complete pass.
- Retain extrapolated playback, profile compatibility, fresh trial identities, route confirmation and real-time separation.
- Use the current workspace directly. It has no Git checkout, so worktree creation and commits are unavailable.

## Review focus

- A failed or partial run must not display an apparently successful final summary. Cover in Task 1.
- Two points cannot establish tracking irregularity, and a retuned reference cannot establish fresh whole-range accuracy. Cover in Task 1.
- Conflicting, stale or copied instance identities must not connect the wrong track. Cover in Task 2.
- A main with no Listener must explain the next action, including when a loaded profile already supports playback. Cover in Task 3.
- Renaming must preserve saved-project loading and expose wintoid in the actual installed CLAP descriptor. Cover in Task 4.

## Task 1 — Calibration summary calculations

**Files**

- Create `crates/voltmaster-link/src/summary.rs` with its unit tests.
- Modify `crates/voltmaster-link/src/lib.rs` to declare the module.
- Read the existing `Status`, `Profile` and `HeldPoint` in `crates/voltmaster-link/src/musical.rs`.

**Interfaces**

Consume `&Status`. Produce a crate-visible `CalibrationSummary::from_status(&Status) -> Option<CalibrationSummary>`, signed offset in cents, optional tracking irregularity in cents, maximum observed error in cents, reference pitch, pass and provenance. Provide `Severity::{Green, Orange, Red}` and exact boundary classification for the three metrics.

- [x] Add tests for constant positive and negative offsets, pure scale changes, a nonlinear response, all six exact fixed threshold boundaries and the 80%/100% tolerance boundaries.
- [x] Add tests for partial passes, invalid measurements, a complete failed pass, two-point grids, historical pass browsing and a recalled profile containing Quick Retune evidence.
- [x] Run `cargo test --offline -p voltmaster-link --lib summary` and establish the failures before implementing the calculation.
- [x] Select the last complete held pass matching the configured grid. Use a loaded profile's held evidence on recall. During an incomplete run, expose incomplete provenance instead of classifying partial data as final.
- [x] Fit the measured inverse response in fractional MIDI units. For each point, use its command and the musical pitch of its measured centre. Anchor the line at the selected range midpoint. The signed tuning offset is the fitted command at that midpoint minus the midpoint, multiplied by 100.
- [x] Calculate tracking irregularity as the largest command residual from that line, divided by its positive fitted command-per-pitch slope and multiplied by 100. Require at least three points. Reject nonfinite or nonpositive fits.
- [x] Calculate final accuracy from the maximum absolute low/high error against each requested note. Classify it against the tolerance used for that pass, with the existing numerical boundary margin.
- [x] After Quick Retune, retain and label the historical full-pass summary and identify the single freshly measured reference separately. Derive summaries from saved evidence without a state-format change.
- [x] Run the new summary tests and `cargo test --offline -p voltmaster-link --test musical_state`.

## Task 2 — Connect the Listener from the main

**Files**

- Modify `crates/voltmaster-link/src/{lib,ipc,location}.rs`.
- Extend `crates/voltmaster-link/tests/{process_pairing,paired_calibration}.rs`.

**Interfaces**

Provide `Endpoint::connect_listener(code: u32)` for a main-side confirmation. Add Listener candidate information to `View`, containing its identifier, code and human-readable host location. Keep existing Listener-side confirmation usable for compatibility tests, while removing it from the production Listener GUI in Task 3.

- [x] Add a failing process test that confirms a same-track Listener from the main, with its GUI unopened, then completes calibration twice on that retained pair.
- [x] Add cases for zero and multiple candidates, a wrong track, reversed order, duplicate project identities, competing live claims and replacement of an expired claim.
- [x] Apply confirmation to the selected opposite role and require compatibility and unambiguous agreement. A conflicting live claim keeps both sides unlinked. Continue rejecting stale messages and reusing the existing random identities, run nonces and monotonic trial ordering.
- [x] Include a bounded human-readable location in discovery advertisements and round-trip Unicode labels safely. Advance the wire version so mixed builds cannot establish an incompatible session.
- [x] Preserve confirmed pairing across repeat runs and index-only changes on a known chain. Preserve disconnection on a real chain move and rejection of invalid serial order.
- [x] Run `cargo test --offline -p voltmaster-link --test process_pairing` and `cargo test --offline -p voltmaster-link --test paired_calibration` with local socket permission.

## Task 3 — One main page and a read-only Listener

**Files**

- Modify `crates/voltmaster-link/src/{views,editor}.rs`.
- Use Task 1's summary and Task 2's candidates and connection action.

- [x] Add headless UI regressions for uncalibrated/no Listener, unlinked candidate, connected, loaded profile without Listener, active calibration, complete failure, success and Quick Retune provenance.
- [x] Replace the two tabs with one page containing live pitch and status, connection information, calibration controls, summaries, graph, pass selector, independently scrollable measurement table and named profiles.
- [x] Put **Connect Listener** in the main. Explain “Add Voltmaster Listener after HW CV Instrument on this track.” when no candidate is available. Provide explicit candidate choices when needed.
- [x] Enable Calibrate with a connected Listener, Recalibrate and Quick Retune with a connected Listener plus a valid profile, and Cancel during a run. Provide the missing prerequisite beside disabled actions.
- [x] Make the Listener GUI a read-only view of its connection, identifier, level and received pitch. Use an identifier where multiple candidate selection needs it.
- [x] Render each summary with its value, label and traffic-light indicator. Include midpoint reference, verified range/tolerance, failure or historical provenance as appropriate. Preserve an unavailable label when a metric cannot be calculated.
- [x] Retain immediate repaint scheduling, active-pass tracking, ASCII sharps and full-width table columns. Test table and control bounds at the product window size using its actual system fonts, including long labels and dense grids.
- [x] Run the UI unit tests, formatting and workspace Clippy. Use the isolated software fixture for host verification when it can run without interrupting the user's hardware session.

## Task 4 — Names, author metadata and delivery

**Files**

- Modify `crates/voltmaster-note-fx/src/lib.rs` and `crates/voltmaster-listener/src/lib.rs`.
- Extend both plug-ins' `tests/host_ports.rs` descriptor checks.
- Modify `packaging/macos/VoltMaster-{NoteFX,Listener}-Info.plist` display metadata and the shared editor titles.
- Update `docs/validation/note-fx-listener.md`.

- [x] Assert display names Voltmaster and Voltmaster Listener, vendor wintoid and the existing IDs `org.voltmaster.note-fx` and `org.voltmaster.listener` through their exported CLAP factories.
- [x] Run the descriptor checks red, change the descriptor and display metadata, then run them green. Retain the existing executable/bundle locations for compatible recall and collision avoidance.
- [x] Run `cargo test --workspace --locked --offline` with local socket permission, `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`.
- [x] Request an independent review of the completed change and resolve important findings.
- [x] Build both signed bundles with `scripts/bundle-macos.sh`, validate both with the official CLAP validator, and inspect the actual built descriptors for wintoid and the agreed names.
- [x] Install through `scripts/install-pair-macos.py`, verify signatures and installed/built equality, and record which Bitwig checks were performed and which need a reload. Verify author filtering in Bitwig after rescanning when the host is available.
