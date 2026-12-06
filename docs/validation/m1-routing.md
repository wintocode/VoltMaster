# Milestone 1 routing evidence

**2 December 2026 · Bitwig discovery confirmed. Hardware verdict pending.** Bitwig Studio 6.1.7 indexed `org.voltmaster.routing-probe`. After reopening Bitwig, the musician confirmed that VoltMaster Routing Probe appeared in the device browser. The engine log identified the Fireface UFX III at 48 kHz with a 128-frame buffer. At the last routing check the oscillator was unpatched.

The installed probe is version 0.1.0 for Apple Silicon, executable UUID `B87CCD62-95D7-36C4-A2F6-7BFCB6ECF25B`. This build includes the Cocoa visibility correction made after the scan. Its bundle matched the validated build byte for byte.

| Test | Route or tap | Commanded value or event | Observation and evidence | Verdict |
| --- | --- | --- | --- | --- |
| Release bundle | arm64 macOS, Clack 0.2.0, egui 0.37.0, egui-baseview 0.9.0, baseview 0.4.2 | Locked release build | Plist validation and strict ad-hoc code-signature verification succeeded. | Pass |
| Official CLAP Validator 0.4.1 | Installed release bundle | 44 checks | 22 passed, 0 failed, 0 warnings, 22 skipped. The validator reports each skip, including checks for optional extensions. Local log in `target/m1-work/validator-installed.log`. | Pass |
| CV and note timing | Clack host calling the exported factory at 48 kHz | MIDI 60 selects 0, MIDI 72 selects +1/64 | Offset 3 of eight yields three zeros then five samples of 0.015625. The value holds across note-off and empty blocks. Check `routing_contract.rs` and `probe.rs`. | Pass |
| Full bench clip | Installed plug-in in an offline CLAP host, 48 kHz, 128-frame blocks | Three MIDI notes with a simultaneous synthetic 250 Hz return peaking at 0.5 | All 306,000 output samples matched. Frames 0–101,999 were zero, 102,000–203,999 were exactly +0.015625, and 204,000–305,999 were zero. The render included the note releases and 125 ms after the final release. Local log in `target/m1-work/bench-render.log`. | Pass |
| Return isolation and real-time allocation | Same host, 32-bit mono, return present/absent | Incoming 0.75 with output held at zero and +1/64 | Every output sample matched the command. The traced process calls made zero allocations or deallocations on the calling thread. | Pass |
| Return peak meter | Mono audio buffers through the Rust CLAP process callback to the editor snapshot | Negative peak of −0.75 after the first frame, followed by cases with absent, constant and silent input | The editor snapshot read 0.75, used the declared constant sample when appropriate and cleared on silence or disconnect. Nonfinite samples were ignored and the other instance's readings stayed independent. | Pass |
| Cocoa editor | Two concurrently processing instances in a native Cocoa host | Twelve attach/show/hide/show/destroy cycles | Each child started hidden, became visible on show, hid on request and detached on destroy. The first editor stayed visible and its processor continued after the second plug-in was destroyed. | Pass |
| MIT distribution check | Locked Apple Silicon dependency graph | cargo-deny 0.22.2 licence check | Passed. Dependency notices are included in the bundle. The editor loads fonts from macOS. | Pass |
| Bitwig discovery | User CLAP folder and Bitwig's ARM64 index | Plug-in scan completed | At 06:40:52 the metadata host read the installed bundle. The index contained the probe ID. See `~/Library/Logs/Bitwig/BitwigStudio.log` and `~/Library/Application Support/Bitwig/Bitwig Studio/index/clap-device-ids.ids`. | Pass |
| Bitwig engine load | Bitwig Studio 6.1.10 | Open the routing probe | The application log recorded “Engine loaded plug-in” for VoltMaster Routing Probe at 21:38:12 on 2 December. | Pass |
| Bitwig instrument and oscillator return | Physical RME input directly, then via input track | Notes 60, 72, 60 with a live return | The isolated test project displayed the note clip, a muted master at −∞ dB and an inactive audio engine. Instrument processing and the physical-input and track-source choices still need live observation. | Unmeasured |
| Digital output integrity | TotalMix hardware-output submix loopback | 0 and +1/64 | Expected signed 24-bit PCM plateau codes 0 and +131072. Capture min/max, channel and polarity per plateau. | Unmeasured |
| Complete musical path | Direct oscillator return recorded into Bitwig | Hold 60, 72, 60 for two seconds each | Record settled Hz, observed wander, and first-to-last difference in cents. | Unmeasured |
| Relative gate timing | Separate Bitwig gate and pitch taps on a common recording clock | Several note-ons with actual pitch steps | Record midpoint-crossing sample indices and signed gate-minus-pitch delay. Identify oscillator settling and return latency separately. | Unmeasured |
| Host transitions | Isolated CV tap and editor block counter | Note release, stop/start, mute/unmute, solo/unsolo, bypass/enable, suspend/resume | Record held value, zero substitution, transients, callback changes and return-audio leakage separately. | Unmeasured |
| Bitwig editor under live input | Real project, notes and oscillator return | Ten reopens and removal of a second instance | Compare with the Cocoa host result. | Unmeasured |

## Reproducing the software checks

Run these commands from the workspace root with cargo-deny and the CLAP validator on the executable search path. Packaging uses the active Rust toolchain's `rust-docs` component for its runtime notices.

```sh
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny --locked check licenses
sh scripts/bundle-macos.sh
clap-validator validate "$PWD/target/dist/VoltMaster Routing Probe.clap"
```

To repeat the native editor check, set `CLAP_INCLUDE` to the official CLAP SDK's `include` directory and run these commands from a macOS desktop session.

```sh
clang -fobjc-arc -framework Cocoa -I "$CLAP_INCLUDE" tests/macos/cocoa-lifecycle.m -o target/cocoa-lifecycle
target/cocoa-lifecycle "$PWD/target/dist/VoltMaster Routing Probe.clap"
```

## Physical bench session

Use the pitch output, gate output and return input that you normally select in HW CV Instrument. In the test project, insert **VoltMaster Routing Probe** on an instrument track. Route that track directly to the dedicated mono RME pitch output at unity gain. Keep the CV out of speaker and headphone mixes. Record the actual channel names, interface reference level, Bitwig hosting and suspension settings, fader/pan, and TotalMix routing with the captures.

Use the supplied MIDI clip on both the probe and the separate gate track. At 120 BPM its note numbers are 60, 72, 60. Each is held for two seconds, with a 125 ms release between notes so the gate can fall. The probe holds pitch through each release. Expected CV plateaus are 0, +0.015625 and 0. A Core Audio MIDI reader verified the three note-on times at 0, 2.125 and 4.250 seconds. [Download the bench clip](m1-routing.mid)

1. Patch the pitch output to the oscillator's 1 V/oct input and its direct audio output to the RME return. Keep audible monitoring on its own track. In Bitwig, try the physical input as the plug-in's sidechain source, then try an audio track fed by that input. Watch the note count, block count and return peak together.
2. Record the direct oscillator return for each step. Measure several groups of settled cycles per plateau. Report `1200 × log2(last Hz / first Hz)` along with the observed variation.
3. Record the dedicated hardware-output submix at unity gain using TotalMix loopback, on a separate pass if it replaces the return input. Export a native-rate PCM capture with dither and normalisation off. Document the exact tap, then restore the oscillator input.
4. Capture gate and pitch together with the same start and offset settings. Positive gate-minus-pitch values mean the gate follows the pitch step. Characterise the host transitions individually. First check bypass on an isolated digital route.

Add recording locations and results to the corresponding rows. A changed gain, missing simultaneous return, or audio leaking onto CV warrants review of that specific routing configuration before changing the plug-in architecture.
