# First Bitwig calibration build

VoltMaster 0.1.0 is an Apple Silicon CLAP instrument with the ID `org.voltmaster.instrument`. Its one mono output carries pitch CV. The mono input receives the oscillator return. The separate routing probe retains its original ID. [Build plan](../superpowers/plans/2026-12-03-first-bitwig-calibration-build.md)

## Bitwig load

On 3 December 2026, Bitwig Studio 6.1.10 scanned `~/Library/Audio/Plug-Ins/CLAP/VoltMaster.clap` at 13:56:15. Its ARM64 index listed both VoltMaster devices. At 14:11:27 the plug-in host created `org.voltmaster.instrument`, loaded the instance state, and the application logged “Engine loaded plug-in”. The engine ran at 48 kHz with 128-frame blocks.

The test project opens with VoltMaster on one instrument track. It has an empty arrangement, a muted master at minus infinity, and no dedicated hardware output assigned. Its preset contains the initial state saved by the installed instrument. The first scratch import omitted Bitwig’s DAWproject preset header. The linked project includes that header and was verified by opening it in Bitwig. [Open the muted Bitwig project](VoltMaster.dawproject) · [Reference DAWproject export](https://github.com/andremichelle/openDAW/issues/563)

The project loaded again at 19:21:47. Clicking the small window icon on the VoltMaster device opened its calibration editor in Bitwig. The editor showed **Uncalibrated**, pitch CV **+0.00000**, a silent return and a 48 kHz sample rate. The project stayed stopped throughout. [Editor in Bitwig](m4-bitwig-editor.png)

## Using this build

Select **VoltMaster** in Bitwig’s Devices browser. In the editor, **Pitch output limits and return settling** sets the allowed signed digital output range for this instance. A new instance starts at zero. Once the dedicated output and direct return are patched, enter the route’s limits and choose **Apply limits**. The defaults are MIDI 36–96 in octave steps, ±2 cents and eight passes. Bitwig owns the pitch destination, return routing and separate gate.

**Calibrate** starts a fresh measurement. **Recalibrate** starts from the active table and verifies the whole chosen grid again. **Cancel** or a failed run clears the calibration and commands zero. On success, the next new note starts playback. The graph shows each pass. Choose a measurement pass to see the pitch, signed centre error, lowest and highest excursions in cents, and any reason a note failed. Keys between measured notes use linear interpolation in semitones.

The initial estimate uses the middle half of the chosen digital interval. Each change discards the return from the entire audio block that first outputs the new CV. The worker then waits for the configured settling interval, provisionally 100 ms, and allows up to 30 seconds of return per trial for low notes. Actual route gain and settling on the Fireface await bench measurements. The instrument supports calibration at 44.1, 48 and 96 kHz. [Pitch measurements](m2-pitch.md) · [Calibration results](m3-calibration.md)

Bitwig project state includes the settings, valid route limits, active table and measurements from the most recent sweep. If a saved run was in progress, the instance recalls uncalibrated. Loading into an instance with configured route limits uses their intersection with the stored interval. Named profile files and Quick Retune are later V1 features.

## Software checks

The integration host loaded the exported CLAP factory, supplied notes, and converted each actual pitch output into a simulated oscillator return with nonlinear tracking. Every accepted measurement began after its command and configured discard time. The instrument calibrated only MIDI 48, 60 and 72, then produced the verified output at the requested note’s sample offset. The test checked all audio process calls for allocations and deallocations. [Closed-loop host](../../crates/voltmaster-instrument/tests/closed_loop.rs)

With a one-second audio block, the host supplied 220 Hz before the new command and 330 Hz on the following block. The first accepted observation was 330 Hz and began at or after frame 52,800 at 48 kHz. Closing and recreating the editor during an active run preserved the calibration. Other fixtures covered a disconnected return, cancelled or interrupted runs returning to zero, stale measurements, corrupted state, output-limit intersection, simultaneous note tuning and note-on in either order, and native note-end events. [Closed-loop tests](../../crates/voltmaster-instrument/tests/closed_loop.rs) · [Project recall tests](../../crates/voltmaster-instrument/tests/recall.rs)

| Check on 3 December 2026 | Result |
| --- | --- |
| Locked workspace | 66 tests passed. Formatting, Clippy with warnings treated as errors, and cargo-deny’s licence check passed. |
| Pitch matrix in release mode | All 3,433 synthetic cases passed across 44.1, 48 and 96 kHz. |
| macOS release | Apple Silicon executable, valid plist and strict ad-hoc signature. The installed bundle matched the build byte for byte. The binary’s SHA-256 is `c00f1abf968e7f4b146b30868559a921f6d15a461206142e809321158fc1aaf5`. |
| Official CLAP Validator 0.4.1 | The installed instrument passed 24 checks, with 20 skipped, zero failures and zero warnings. The separately rebuilt probe passed 22, with 22 skipped, zero failures and zero warnings. |
| Installed Cocoa editor | Twelve attach, show, hide, reopen and destroy cycles at the declared 700 × 650 size, with two instances processing concurrently. The surviving instance continued after the other was destroyed. [Cocoa harness](../../tests/macos/cocoa-lifecycle.m) |

```sh
cargo test --workspace --locked
cargo test -p voltmaster-core --release --locked --test pitch full_matrix -- --ignored --exact
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny --locked check licenses
sh scripts/bundle-macos.sh instrument
clap-validator validate "$PWD/target/dist/VoltMaster.clap"
```

## AJH VCO on Fireface output 3

On 3 December 2026 the musician reported patching Fireface output 3 to the AJH VCO with the output reference set to +19 dBu. Measurement pass 3 covered MIDI 36–96 in octave steps at ±2 cents. C2 returned 65.839 Hz at zero CV, 11.42 cents sharp. C3 and C4 were within tolerance at digital outputs +0.32801 and +0.65907. C5, C6 and C7 each showed +0.70000 and returned 285.092–285.117 Hz. This pass reached the positive limit before C5. [Measurement table from Bitwig](m4-ajh-output3-pass3.png)

The C3–C4 octave took 0.33106 of digital output. A 1 V/oct input driven by an unbalanced output at RME’s nominal +9.5 V full scale would take about 0.105 per octave. That difference is consistent with roughly 10 dB of attenuation across the pitch route. [Fireface manual, section 20.3](https://rme-audio.de/downloads/fface_ufx3_e.pdf#page=44) · [AJH VCO manual, page 2](https://ajhsynth.com/pdf/MiniMod%20VCO%20User%20Manual.pdf#page=2)

In a second test the **Audio 2** track showed limits of −1.0000 and +1.0000, MIDI 36–99 in seven-semitone steps and a ±2-cent tolerance. On pass 3 the five measured notes from G2 through B4 passed. C2 used −0.00463 and had a centre error of +1.05 cents, with an observed high of +2.93 cents. The four notes above B4 all showed +1.00000 and returned 536.196–536.247 Hz. The G2 and B4 readings give 0.33109 of digital output per octave, matching the first test. [Seven-semitone measurement in Bitwig](m4-ajh-output3-seven-semitones.png)

The musician then confirmed that Bitwig’s **Audio 2** track fader read **−10 dB**. That gain scales the CV to 31.6% of its incoming level and accounts for the observed response. At 0.0 dB the same patch should need about 0.105 per octave and +0.55 for MIDI 99. A repeat pass at unity will test that prediction.

Open bench checks include the digital output tap, host transitions, pitch/gate timing and three consecutive calibrations on the unchanged oscillator. [Bench setup and evidence](m1-routing.md)
