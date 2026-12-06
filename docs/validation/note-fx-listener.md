# Voltmaster and Voltmaster Listener

## Current calibration status

The signed pair completed production calibration inside Bitwig Studio 6.1.10 on 5 December, using a muted software track containing Note FX → FM-4 → Listener. Transport was stopped during calibration. The selected grid was MIDI 36–96 in 12-semitone steps with ±2-cent tolerance. Discovery swept one held carrier continuously before verification. Pass 3 completed with every observed extreme inside ±0.06 cents. The saved project was closed and a copy reopened. Note FX restored **Calibrated** and the complete measurement table. Playing the saved MIDI clip through that recalled curve produced 439.997 Hz for A4 at the Listener.

The reproducible fixture is [VoltMaster software routing calibrated](VoltMaster%20software%20routing%20calibrated/VoltMaster%20software%20routing%20calibrated.bwproject). Its folder includes the Bitwig project marker. The master is muted and its gain is at minimum. The [captured calibration](note-fx-calibrated-bitwig.png) shows the verified pass. This fixture uses a software sine oscillator. The subsequent AJH/RME bench results are recorded below. Physical gate voltage and pitch-jack behavior after release still require measurement.

The original FM-4 factory patch decayed to silence despite a held gate, producing **NoSignal**. Increasing AEG sustain produced a sustained but ambiguous pitch from the modulated patch. Setting operator 1's self-modulation and operator 2's modulation into operator 1 to zero gave a stable sine and enabled the full run. Other operator outputs were already off. These edits were confined to the software fixture.

The offline workspace suite passed, as did the additional carrier-rendering check and the extended pitch detector matrix. The carrier check generated exactly one note-on, 501 pitch events from MIDI 36 to 96 at 2 ms intervals, and one final release. The signed pair passed CLAP validation with 46 passes, zero failures, zero warnings and 42 skipped checks. Formatting and Clippy checks passed. Opt-in diagnostics report return peak, note/tuning counts, drive acknowledgements and calibration phase.

## Try the calibration build

1. Make one Bitwig instrument track. Insert **Voltmaster**, **HW CV Instrument**, and **Voltmaster Listener**, in that order.
2. Select the pitch output, gate output and oscillator audio return on **HW CV Instrument**. Set its tuning mode to **Manual** and its octave range to **10**. Use the same root note, patch and interface gain for later playback.
3. Open **Voltmaster** and click **Connect Listener**. If several eligible Listeners are present, select the intended project/track/instance from the menu. The Listener window does not need opening. Select the note range, step and tolerance, then click **Calibrate**. The instrument generates its own notes. The modular can be replaced by a software instrument for this check.
4. Discovery searches for the low note, then sweeps upward on a held carrier. Verification measures the selected notes. Brief bends around each held note check that the return follows this particular track. **Calibrated** means that the complete final pass was inside tolerance at both observed pitch extremes.
5. Play MIDI into the same track. The main stores the inverse curve in the Bitwig project. You can remove the Listener after success. Keep it for live monitoring or Quick Retune. To use the curve elsewhere, expand **Named profiles**, enter a name and save. **Browse** restores a saved profile.

The confirmed live pair is retained for repeat calibration and retuning. Moving or recreating an instance requires a fresh link. A failed or cancelled run clears the active correction. Normal performance notes remain suppressed until another calibration succeeds or a saved profile is loaded.

## Measured software routing

Bitwig Studio 6.1.10 on Apple Silicon hosted Note FX → stock FM-4 → Listener. The three tracks played into a muted master. One track held A4 and the other two had identical display names. The Note FX emitted one note-on and one +0.5-semitone tuning event exactly one second later in the exported CLAP test at 48 kHz.

| Track | Note FX process | Listener process | Observed settled median |
| --- | --- | --- | --- |
| Held A4 | 69169 | 69171 | 440.031 Hz before the bend, 452.970 Hz after |
| First identically named track | 69172 | 69173 | 220.088 Hz |
| Second identically named track | 69174 | 69175 | 330.137 Hz |

The table uses the changed readings logged at least 250 ms after the observed note or bend. FM-4 used its factory sound, which exhibits some variation. The underlying values and timestamps are in the [captured readings](note-listener-bitwig-readings.csv). The shared-host run put all six endpoints in process 68088. For the separate-host run only these two product-specific **Individually** overrides were enabled. Both overrides were restored after the run.

Bitwig supplied distinct track IDs and the correct device order in one project. Opening an exact copy preserved the *same* project and track UUIDs. The shipping adapter therefore requests manual confirmation. A known different track, branch or reversed order is ineligible even with a matching code. Separate run and sequence values identify held measurements. The moved-Listener regression injects old samples after a move and checks that the new main starts without a reading.

## Calibration and playback evidence

The socket integration test exercises a detuned synthetic oscillator with slope 0.96 and a 1.25-semitone offset. Both workers run, the main issues a smooth ramp and then the Listener measures three fresh held trials including their track-identification bends. The test removes the Listener and independently checks an interpolated pitch against the known oscillator law. Separate solver tests check ten notes on the MIDI 36–99 by 7 grid against a curved response and reject the earlier unstable C2 example. Exported CLAP tests cover fractional held bends, corrected playback from saved state, note identity, buffer offsets and mono/stereo unity pass-through.

The native hardware pitch and gate lines require measurement on the rig. In particular, Bitwig owns the actual pitch jack after Note Off. The plug-in releases its carrier and suppresses further performance after cancellation or failure. A silent return does not establish physical DC zero. The previously observed AJH/RME measurements used the original direct-CV instrument.

## First AJH/RME run, 5 December

The user tested MIDI 48–72 in octave steps, ±2 cents, eight passes, with HW CV Instrument Octave Range 9.57. The run failed at its pass limit and left no active correction. The screenshots show the following rounded values.

| Pass | Target MIDI | Command | Return Hz | Centre error, cents | Observed cents |
| --- | --- | --- | --- | --- | --- |
| 1 | 48 | 36.709 | 131.122 | +4.09 | +3.87 to +4.38 |
| 1 | 60 | 48.708 | 262.093 | +3.09 | +2.42 to +3.67 |
| 1 | 72 | 60.708 | 524.012 | +2.52 | +2.20 to +2.75 |
| 7 | 48 | 36.484 | 130.291 | −6.92 | −7.13 to −6.69 |
| 7 | 60 | 48.582 | 261.868 | +1.61 | +0.90 to +2.13 |
| 7 | 72 | 60.611 | 524.264 | +3.35 | +3.14 to +3.55 |
| 8 | 48 | 36.566 | 131.021 | +2.75 | +2.61 to +2.97 |
| 8 | 60 | 48.566 | 261.869 | +1.61 | +0.95 to +2.22 |
| 8 | 72 | 60.577 | 523.572 | +1.06 | +0.90 to +1.21 |

Assuming locally unit command-to-pitch slope, the pass 1 to pass 8 differences imply upward common offsets of approximately 12.96, 12.72 and 11.64 cents respectively. This suggests a changing tuning offset, with the source still undetermined. C3 also overshot between passes 7 and 8, while C4's small command change had almost no measured effect. A solver-only simulation with a 1.5-cent upward offset per pass and a 0.7-cent observed spread converged, so that simple drift model does not reproduce the hardware failure. Further hardware evidence is needed before changing the solver or attributing the failure to warm-up. Non-default scaling and ±17.5-semitone offsets also passed solver-only checks.

## Warmed AJH/RME and tighter tolerance

The user confirmed the oscillator had just been switched on for the failed first run, with no external pitch modulation. With the oscillator left powered on and HW CV Instrument still at 9.57, a fresh MIDI 48–72 run succeeded on verification pass 1. Its largest observed error was +1.36 cents. A subsequent MIDI 36–84 run, again in octave steps, also succeeded on pass 1 at ±2 cents.

| Target MIDI | Command | Return Hz | Centre error, cents | Observed cents |
| --- | --- | --- | --- | --- |
| 36 | 24.132 | 65.418 | +0.30 | +0.03 to +0.55 |
| 48 | 36.159 | 130.873 | +0.79 | +0.50 to +1.07 |
| 60 | 48.180 | 261.726 | +0.67 | +0.13 to +1.19 |
| 72 | 60.200 | 523.411 | +0.53 | +0.16 to +0.73 |
| 84 | 72.223 | 1047.364 | +1.43 | +1.27 to +1.58 |

A later run at ±0.5 cents stopped at MIDI 60 because its observed range, −0.29 to +0.97 cents, spanned 1.26 cents. That exceeds the permitted 1-cent total span. The measured median error was +0.37 cents. This run correctly failed and cleared the active correction. The source of the measured variation has not been isolated between the oscillator, return path and pitch estimation.

## GUI repaint regression

The user reported that clicks appeared to update only after subsequent mouse movement. baseview 0.4.2's immediate main-thread waker enables the display link during a draw without recording the pending-frame flag. The draw then disables that link. The product editor now retains immediate egui repaint requests through `WindowContext::request_redraw`. The standalone macOS reproducer at `crates/voltmaster-clap-ui/examples/repaint-check.rs` rendered one frame using the upstream callback alone and three with the fix, without any mouse or keyboard input. The update still requires a Bitwig reload and user verification. Repeated per-run manual linking remains in the current pairing implementation.

## Passing points during an incomplete pass

The user's later 3-semitone-grid screenshots showed unchanged commands rising approximately 0.8 cents per sweep, interleaved with recently corrected commands returning near zero. The local solver preserved commands whose last measured range was inside tolerance. Under a moving common offset this allowed passing points to drift out while the solver corrected other points. A regression with curved tracking and a common 0.83-cent shift per pass reproduced a passing command remaining pinned. The solver now recentres passing points using the current sweep's fitted slope when the whole pass has not succeeded. Failing points continue to use the existing local correction and bracketing logic. Fully passing sweeps still finish immediately, and every final point still requires measured extremes inside tolerance. The regression now recentres and converges. Existing outlier recovery, limit handling and core tests passed.

Two screenshots also appeared to show teal centre-error text with observed maxima of +2.04 and +2.08 cents at a displayed ±2.0-cent tolerance. A regression verified that the current source colours both cases amber and rejects them for acceptance. The screenshot discrepancy remains unresolved and needs verification with the reloaded GUI. No acceptance-rule relaxation was introduced.

## Pass timing, sharp labels and table scrolling

The user confirmed the reloaded solver completed MIDI 36–84 in 3-semitone steps at ±2 cents. The screenshot contained 17 accepted measurements with a largest observed deviation of +1.37 cents. The user also confirmed the GUI repaints, but the displayed pass lagged the next pass's audible notes. The pass selector had followed the last completed held measurement, so it could remain on the old pass during the two identification bends and acquisition of the first target in the new pass.

The controller now publishes the active pass before issuing its first identification bend, and the GUI follows that pass while new measurements arrive. Start, finish, cancellation and profile recall clear the transient active-pass field. The socket calibration regression checks that a verification status has an active pass even before its first result. That test failed before the controller update and passed afterward. Sharp labels now use ASCII `#`, including `C#4 (61)` and `D#2 (39)`, with a regression for both names. The measurement table has its own bounded vertical scroll area below the graph, with the calibration controls outside it. The scrolling choice interprets the user's request as applying to the measurement rows. The rebuilt pair passed CLAP validation, but the revised layout and perceived timing still require verification in Bitwig after reload.

## Isolated D#3 estimate and recovery

In a later live run, the user captured D#3 (MIDI 51) at command 38.334, return 151.630 Hz, centre −44.34 cents, observed −44.60 to −44.12 cents, while adjacent notes were near target. A subsequent capture showed command 38.329 and −44.85 cents. It later recovered to command 38.778, return 155.585 Hz, centre +0.24 cents and observed −0.05 to +0.50 cents. The pass numbers and final run outcome were not supplied.

The code's initial inverse curve uses the first adjacent sweep readings that cross each target. A transient sweep estimate is therefore a possible source of an isolated initial knot error. The first refinement preserves seed curvature while correcting global offset and tracking, before local verification corrects individual knots. A 17-point solver regression seeded MIDI 51 0.45 semitones low and reproduced recovery. It verifies that the incorrect point cannot yield a published curve and that all 17 final points pass before success. This establishes recovery behavior, without establishing the origin of the user's initial outlier. No solver change was made for this capture.

## Full-width scrolling, retained linking and shorter identification

The user requested full-width measurement scrolling, less delay between notes and removal of repeated manual linking. The measurement scroll area now disables horizontal auto-shrinking. Listener presents eligible Note FX senders as buttons, removing number entry. A known different track remains ineligible. The confirmed live pair survives a repeat calibration, while moves/recreated instances invalidate it. Multiple eligible senders remain explicit choices using the identifier shown on the main. Links remain transient across project reload.

Review caught that the original repeat test stopped after restarting discovery. A complete second calibration reproduced a stale-run ordering failure. The Listener now orders trials using both the fresh run identifier and the monotonic session message sequence. This admits later runs and rejects old/released trial replay. A regression completes two full calibrations after one manual confirmation. The wire protocol is VM3, distinguishing the explicit identification/tuning request field from earlier builds. Reload both plug-ins together.

Each ordinary held acquisition still skips 200 ms for settling and measures six independent windows. The two per-point identification bends now use two windows each with the same settling allowance. Ordinary 100 ms windows give an acquisition floor of approximately 1.6 seconds per target, compared with 2.4 seconds previously, plus message/host overhead. Low fundamentals may require longer windows. Tests exercised 440 Hz and 65.4064 Hz with 128-, 2048- and mixed blocks reaching 4096 samples. They verify two identification windows versus six full tuning windows and equal per-window durations across block sizes. The shorter mode is an explicit trial kind, independent of the musician's tolerance. The final tuning acceptance still uses both measured extremes. Actual hardware speed and large-buffer round-trip behavior remain to be checked after reload.

Review also identified a profile-recall race with calibration startup. An outer control mutex now serializes controller ticks and profile restoration. A regression reproduces the race and checks 64 controlled schedules. Changes passed link unit and socket tests, including complete repeated calibration. The earlier test that only reached discovery is superseded.

## Playback outside the calibrated range

The user approved continuing the slope of the nearest calibrated interval beyond each end. `CorrectionCurve` retains command bounds and extrapolates continuously. Playback selects an adjacent segment inside the verified grid and applies the actual command limits after interpolation or extrapolation. This also handles fractional bends beyond MIDI 0–127 when command headroom remains. Existing saved profiles use their stored calibration points for this behavior. Performance labels out-of-grid sounding targets as estimated.

Tests cover unequal edge slopes, both boundaries, fractional crossings, command limits, saved-profile CLAP note identities and event offsets, and expressive targets −2 and 129 with remaining command headroom. The previous calibrated-range-clamp assertions were updated to the approved continuation behavior. Actual Bitwig playback beyond the verified range is pending a reload and hardware check.

## Full-width table text and device insertion

The user reported that the scroll viewport filled the window but the table text still occupied only part of it. A headless test with the product's system fonts reproduced a 455-pixel table in a 640-pixel area. The table now assigns proportional column widths, with additional space for the observed range, and aligns numerical columns to the right. Tests at 640 and 1000 pixels check both the complete table width and the right edge of its final header text. The layout requires host verification after reload.

Adding a sequencer upstream could renumber both devices and revoke a manually confirmed link. `set_location` now preserves the live pair for index or description changes when the nonempty project and chain identities are the same. A real chain change or an unknown identity still invalidates confirmation. A regression first reproduced the revoked pair, then passed after the fix. It also checks reversed main/Listener order disconnects, restoring valid order reconnects, and a move to another track disconnects. Host-induced audio interruption can still invalidate an active calibration independently of the confirmed pairing.

## Moving-pitch phase estimate near D#3

The user reported the same isolated D#3 issue after deliberately retuning the VCO. A synthetic continuous ramp reproduced it in the real Listener analysis path. Long low-note frames are retained until the reported frequency exceeds 160 Hz. Around D#3 (155.56 Hz), a 0.5-second frame at 48 kHz has two 0.25-second halves and a 4 Hz phase-cycle ambiguity. The old phase calculation used the second half's spectral frequency to select the cycle count for phase advance across both half-window centres. During an upward ramp, that frequency can lie far enough above the full-window midpoint to choose the adjacent cycle. Direct regressions reproduced errors of approximately +41 to +46 cents across waveforms and sample rates.

`phase_frequency` now uses the mean of the corresponding first- and second-half spectral frequencies to resolve the integer cycle count. The returned frequency remains phase-derived. The change applies to all frequencies. A red/green check restored the original calculation temporarily, observed the focused regression fail, and restored the fixed source. Broader tests cover upward and downward sweeps at 1.8 and 2 semitones per second from C2 through C6 for sine, band-limited saw and triangle signals at 44.1, 48 and 96 kHz. The real Listener pipeline test traverses its long/short-window transition, fits the full 17-point grid, and allows the existing slower retry when sweep timing is uncertain. The user has yet to verify the corrected sweep estimate on the hardware.

The user separately reported normal MIDI playback matched a VST synth on the same sequence, while bypassing VoltMaster made the analog oscillator substantially out of tune. This is musician-reported hardware playback evidence, without an independently captured audio comparison.

The combined sweep/table/reindex build passed the fresh full workspace suite, the held-out steady-pitch matrix at all three sample rates, formatting, Clippy and signed-bundle verification. CLAP validation reported 46 passes, zero failures, zero warnings and 42 skipped checks. Both bundles were installed for the next host reload. The revised hardware sweep, table presentation and live sequencer-insertion behavior require user verification after reload.

## Approved interface and report update — 5 December 2026

The main is now **Voltmaster**, the companion **Voltmaster Listener**, and both exported CLAP descriptors use vendor **wintoid**. Existing CLAP IDs, profile formats, executables and installed bundle paths are unchanged. The installed filenames remain `VoltMaster Note FX.clap` and `VoltMaster Listener.clap`, avoiding a collision with the older direct-CV prototype.

The main has one page with live pitch, connection instructions, calibration controls, summaries, pass history, graph, independently scrollable full-width notes, and named profiles. The Listener window is read-only. Main-side choices include host location and instance information. GUI confirmation binds the chosen full random ID and version, rechecks availability and rejects a Listener claimed by another live main. The short-code API remains for compatibility tests. Discovery and session messages now use VM4, so both plug-ins must be updated together.

The three coloured indicators accompany numeric values. Tuning offset is signed MIDI-command correction at the selected range midpoint, green through 5 cents and orange through 50 cents. Tracking irregularity removes fitted offset and scale, green through 2 cents and orange through 10 cents. Final accuracy is the worst absolute observed extreme, green through 80% of the run tolerance and orange through 100%. Larger values are red. Two points do not establish irregularity. A partial latest pass has no final summary. A complete stopped pass with no accepted profile is explicitly failed, including a solver rejection whose individual errors happened to lie inside tolerance. Changing the next run's settings cannot relabel previous evidence. Quick Retune identifies its freshly checked single reference and preserves explicitly historical full-range results.

Headless tests exercise all connection/result states and actual mouse clicks on disabled/enabled actions, use the product system fonts at 680×550, check long candidate labels and dense-grid text width, and retain the separate full-width table regression. Socket tests exercise main-side confirmation, two consecutive calibrations without Listener UI, code/identity mismatch, stale versions, occupied candidates, departed-peer replacement, copied project IDs, wrong track/order, and harmless device insertion. Independent source review identified four important edge cases in reporting and discovery; regressions reproduced them and the update addresses all four.

Delivery verification passed 121 workspace tests, formatting and Clippy. CLAP validation returned 46 passes, zero failures, zero warnings and 42 skips. Both installed bundles have valid ad-hoc signatures and are byte-for-byte identical to the built bundles. Dynamic reads of the packaged factories returned the retained IDs, the two agreed names, and vendor wintoid.

The muted calibrated fixture reopened in Bitwig 6.1.10. It initially displayed missing placeholders during startup indexing, then loaded both existing instances without replacement or state edits. Its saved calibration and full note evidence recalled successfully. Bitwig retains saved device names in the window title, while the new editor heading reads Voltmaster. The main-side Connect Listener button established the link with the Listener window unopened. A fresh MIDI 36–96 by 12 calibration completed on pass 1, worst observed error 0.05 cents; all three metrics were green. Screenshots show [recalled state before connection](voltmaster-single-page-recall.png) and [fresh calibration](voltmaster-single-page-calibrated.png). These checks use the software fixture, not new hardware measurements.

Quick Retune then verified C4 with observed error −0.04 to −0.01 cents. Its [report](voltmaster-quick-retune-report.png) explicitly labels the 0.05-cent whole-range result historical and names the fresh C4 reference. The [Listener window](voltmaster-listener-read-only.png) was opened afterward and showed connection, identifier, return level and pitch without linking buttons. Bitwig's browser was filtered by Vendor **wintoid** and showed exactly **Voltmaster** and **Voltmaster Listener**, as [captured](voltmaster-wintoid-vendor.png). The legacy prototypes remain under their earlier vendor. The software test project was not overwritten.
