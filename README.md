# Voltmaster

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**Voltmaster is free, open-source software released under the [MIT License](LICENSE).**

Calibrate an external synthesizer oscillator and play it in tune from Bitwig Studio. Voltmaster measures the complete pitch-control path and corrects tuning offsets, tracking scale and nonlinear response.

The current implementation is a pair of CLAP plug-ins, authored by **wintoid**, developed and tested with Bitwig Studio on Apple Silicon macOS.

- **Voltmaster** transforms note pitches using the measured calibration.
- **Voltmaster Listener** measures the oscillator audio returned through Bitwig. It is needed for calibration, Quick Retune and live pitch measurements; it can be removed after successful calibration.

Bitwig's **HW CV Instrument** handles pitch/gate outputs and audio return routing. Voltmaster does not access the audio interface directly.

![Voltmaster calibration interface](docs/validation/voltmaster-single-page-calibrated.png)

## Use in Bitwig

1. Add **Voltmaster → HW CV Instrument → Voltmaster Listener**, in that order, on one instrument track.
2. In HW CV Instrument, select the hardware pitch output, gate output and oscillator audio return. Use its **Manual** tuning mode and a fixed octave range, for example **10**. Keep those settings and the signal path unchanged after calibration.
3. Feed a sustained oscillator signal back to HW CV Instrument. A direct oscillator output is useful for calibration. Allow an analogue oscillator to warm up before measuring it.
4. Open Voltmaster and click **Connect Listener**. The Listener window does not need to be open.
5. Choose the note range, semitone step, tolerance and pass limit, then click **Calibrate**.
6. After **Calibrated**, play notes into the track. The calibration is stored in the Bitwig project. **Named profiles** can save and reload it separately.

**Calibrate** starts a fresh search. **Recalibrate** starts from the existing correction. **Quick Retune** checks one reference and adjusts the overall tuning offset; it does not verify the entire range again.

The measurement graph and table show the selected calibration notes and both observed pitch extremes. The three summary indicators report tuning offset, tracking irregularity and achieved accuracy. Intermediate notes are interpolated, and notes beyond the calibrated range continue the nearest interval's slope within available command limits. Their accuracy has not been independently verified.

A failed or cancelled run clears the active calibration and suppresses normal note output until calibration succeeds or a saved profile is loaded. Use dedicated CV outputs isolated from speaker and headphone monitoring.

## Build and install on macOS

Prerequisites are a recent stable Rust toolchain, the `rust-docs` component, Python 3, and Xcode or its command-line tools. The packaging script uses the Rust library copyright notice supplied by `rust-docs`.

```sh
rustup component add rust-docs
sh scripts/bundle-macos.sh note-fx
sh scripts/bundle-macos.sh listener
python3 scripts/install-pair-macos.py
```

The scripts build and locally sign both bundles, then install them under `~/Library/Audio/Plug-Ins/CLAP/`. Let Bitwig finish scanning, or reload the plug-ins if an older build is already loaded. Update both plug-ins together.

For saved-project compatibility, the bundle filenames remain `VoltMaster Note FX.clap` and `VoltMaster Listener.clap`. Their browser names are **Voltmaster** and **Voltmaster Listener**, under vendor **wintoid**.

## Development and validation

```sh
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Some integration tests use local Unix-domain sockets. The additional extended pitch-detector matrix is opt-in:

```sh
cargo test -p voltmaster-core --release --locked --test pitch full_matrix -- --ignored --exact
```

The workspace contains the current pair, shared calibration/pitch analysis and UI code, and earlier routing/direct-CV prototypes retained for development history. Build the `note-fx` and `listener` targets for the current product.

See [validation results and test setup](docs/validation/note-fx-listener.md) and the [current interface design](docs/superpowers/specs/2026-12-05-voltmaster-interface-and-calibration-report-design.md). The original project brief and older design documents record earlier decisions that were subsequently revised.

This is an early implementation. Hardware testing has included an AJH VCO with an RME interface; the software fixture and simulated tests cover additional responses. These results do not establish compatibility or accuracy for every oscillator, interface or host.

## Questions and bug reports

Please use [GitHub Issues](https://github.com/wintocode/VoltMaster/issues) for questions and bug reports. Include your Bitwig and macOS versions, plug-in settings, and steps to reproduce the problem.

## License

Copyright © 2026 VoltMaster contributors. **MIT License**—you may use, modify and redistribute Voltmaster, including commercially, subject to the notice requirements in [LICENSE](LICENSE). The software is provided without warranty.

Third-party components retain their own compatible licenses. Required notices are recorded in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and included in packaged bundles alongside the MIT license and Rust library notices. [deny.toml](deny.toml) defines the dependency-license policy.
