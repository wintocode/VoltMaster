# Voltmaster interface and calibration report

## Agreed outcome

Use **Voltmaster** for the main plug-in and **Voltmaster Listener** for its companion. Give the main one page containing live pitch, connection state, calibration controls, results and profiles. Show a value and a red, orange or green indicator for tuning offset, tracking irregularity and final accuracy.

The user approved this design and subsequently selected **wintoid** as the author/vendor metadata for both plug-ins.

## Approaches considered

The existing Performance and Calibration tabs place setup and playback information on different pages. A single page keeps the current state and actions visible together. The user chose the single page.

Listener-side linking requires opening the companion to complete setup. Main-side linking makes the next action available where the user starts calibration. The user chose main-side linking and a read-only Listener GUI.

A single severity light would combine overall tuning, tracking and achieved accuracy. The user chose three values with individual lights so each property can be assessed.

## Main page

Place live target pitch, returned pitch, cents error and status at the top. Keep the connection state and its action beside the calibration controls. Keep the note range, step, tolerance, pass limit and Calibrate, Recalibrate, Cancel and Quick Retune actions on this page.

Show the three summary metrics after a result is available. Retain the error plot and the full-width, independently scrollable measurement table. Preserve pass-history selection and access to named profiles. The active pass is displayed before its first identification bend.

## Connection states

- With no eligible Listener, explain “Add Voltmaster Listener after HW CV Instrument on this track.”
- With an eligible unlinked Listener, provide **Connect Listener** in the main window. If several are eligible, show explicit choices with enough host location and instance information to identify them.
- With a confirmed link, show the connected state and enable calibration actions supported by the current profile.
- With a saved calibration and no Listener, show that playback is ready and explain that the Listener enables calibration, retuning and live measurements.

The Listener GUI displays connection state, return level and measured pitch. Connection controls belong in the main window. Preserve live pairing across repeat runs and harmless device renumbering. Retain track/order checks, fresh run identifiers and acoustic route confirmation.

## Metric definitions

The values describe the combined oscillator/interface mapping. Derive them from existing measured calibration data without adding another sounding pass.

**Tuning offset** describes the signed whole-range shift. Fit a straight line to the calibration mapping and evaluate its required MIDI correction at the midpoint of the selected range. Display the reference note with the value. This midpoint reference is an implementation proposal so that an overall tracking slope has a defined anchor. Use cents for small shifts and semitones for large shifts. A positive value means the MIDI command needed raising.

**Tracking irregularity** is the largest departure from that fitted straight line after its offset and slope have been accounted for. Express it as equivalent pitch cents using the fitted slope. It describes the nonlinear correction required. With only two calibration points, display insufficient information for this assessment.

**Final accuracy** is the largest absolute observed pitch error across both extremes of every point in the final complete verification pass. Use the selected tolerance for its light. Include the verified range and tolerance with the result.

Use the same complete pass for a summary's values. Identify a failed complete pass as failed. For partial or unusable evidence, show an unavailable or incomplete value. Historical pass browsing does not change the end-of-run summary. After Quick Retune, explicitly identify its single freshly checked reference and the historical full-range verification.

## Agreed traffic-light thresholds

| Metric | Green | Orange | Red |
| --- | --- | --- | --- |
| Absolute tuning offset | At most 5 cents | Above 5 through 50 cents | Above 50 cents |
| Tracking irregularity | At most 2 cents | Above 2 through 10 cents | Above 10 cents |
| Final accuracy | At most 80% of the selected tolerance | Above 80% through 100% | Above the selected tolerance |

Colours accompany text and values. An unavailable metric has an explanatory label. Calibration success still requires every verified extreme inside tolerance. The colour thresholds describe the result and never relax that acceptance rule.

## Compatibility and verification

Apply the agreed display names in the browser and windows. Preserve the existing CLAP identities for project recall. Use the existing installed bundle paths to avoid a filename collision with the legacy direct-CV prototype. Existing profiles provide their saved calibration data for summaries.

Check exact threshold boundaries, signed offsets, pure scale changes, nonlinear mappings, incomplete evidence and Quick Retune provenance. Check main-side connection with zero, one and multiple candidates, copied projects, wrong track/order, reconnection and device insertion. Exercise the single-page layout and read-only Listener, then validate both signed plug-ins and verify the interface in Bitwig.
