# Voltmaster

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**Voltmaster is free, open-source software released under the [MIT License](LICENSE).**

Calibrate an external synthesizer oscillator and play it in tune from Bitwig Studio. Voltmaster measures the complete pitch-control path and corrects tuning offsets, tracking scale and nonlinear response.

The current implementation is a pair of CLAP plug-ins, authored by **wintoid**, developed and tested with Bitwig Studio on Apple Silicon macOS.

- **Voltmaster** transforms note pitches using the measured calibration.
- **Voltmaster Listener** measures the oscillator audio returned through Bitwig. It is needed for calibration, Quick Retune and live pitch measurements; it can be removed after successful calibration.

Bitwig's **HW CV Instrument** handles pitch/gate outputs and audio return routing. Voltmaster does not access the audio interface directly.

![Voltmaster calibration interface](docs/validation/voltmaster-single-page-calibrated.png)

## Download and install on macOS

Download **Voltmaster-v0.1.0-macos-arm64.zip** from the [v0.1.0 testing release](https://github.com/wintocode/VoltMaster/releases/tag/v0.1.0), under **Assets**. The automatically generated “Source code” archives do not contain compiled plug-ins.

This download is for **Apple Silicon Macs (arm64)** and a native Apple Silicon host. It is not an Intel or universal build. The binaries target macOS 11 or later; testing has been on macOS 27.2.1 with Bitwig Studio 6.1.10. Other macOS and host versions have not yet been validated. This is an early testing release.

### Install both plug-ins

1. Quit Bitwig before installing or replacing either plug-in.
2. Double-click the downloaded ZIP to extract it. Open the extracted `Voltmaster-v0.1.0-macos-arm64` folder.
3. In Finder, choose **Go → Go to Folder…** and enter `~/Library/Audio/Plug-Ins/`. Create a folder named `CLAP` inside it if it does not already exist.
4. Copy **VoltMaster Note FX.clap** and **VoltMaster Listener.clap** into `~/Library/Audio/Plug-Ins/CLAP/`. Copy each entire `.clap` bundle, not just its contents. Replace older copies of both together if prompted. Installing in your own Library does not normally require administrator privileges.
5. Start Bitwig and let its plug-in scan finish. In the browser, look under vendor **wintoid** for **Voltmaster** and **Voltmaster Listener**. If they are missing or blocked, follow the approval steps below, then restart Bitwig and rescan the CLAP location if necessary.

The older bundle filenames preserve saved-project compatibility. These plug-ins are loaded by Bitwig; they are not standalone apps that you open by double-clicking.

### Choosing to allow this non-notarised release

**These bundles are ad-hoc signed, not Developer ID signed or notarised by Apple.** macOS may therefore block them after downloading. Ad-hoc signing checks bundle integrity; it does not establish a verified developer identity or mean Apple has checked the software.

Only proceed if you have decided to trust this release. Obtain it from [this project's GitHub Releases page](https://github.com/wintocode/VoltMaster/releases). A SHA-256 checksum file is provided alongside the ZIP to check that your download matches the uploaded file; it is not an Apple security approval.

First try Apple's approval route after Bitwig reports the blocked plug-in:

1. Open **System Settings → Privacy & Security** and scroll to the **Security** section. On older macOS versions this is **System Preferences → Security & Privacy → General**.
2. If macOS shows a blocked item corresponding to one of these Voltmaster bundles or its executable, choose **Open Anyway** and confirm your choice. Approve only the item you recognise. Repeat for the second plug-in if macOS asks separately.
3. Restart Bitwig and let it scan again. The exact wording and availability of this approval depend on the macOS version and how the host scans plug-ins. See [Apple's explanation of opening software from an unidentified developer](https://support.apple.com/en-us/102445) and [its guidance for downloaded plug-ins](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

If there is no usable approval button for these plug-in bundles, you can instead explicitly remove the download-quarantine flag from **just these two installed bundles**. Quit Bitwig, open **Terminal**, and paste these two lines:

```sh
xattr -dr com.apple.quarantine "$HOME/Library/Audio/Plug-Ins/CLAP/VoltMaster Note FX.clap"
xattr -dr com.apple.quarantine "$HOME/Library/Audio/Plug-Ins/CLAP/VoltMaster Listener.clap"
```

This is a deliberate trust override for these downloaded files. It does not notarise them, scan them for malware or disable Gatekeeper globally. Do not run it on software you do not trust. No `sudo` is needed for the user-Library installation above. Managed Macs may have policies that prevent loading unapproved software.

Restart Bitwig and rescan after running the commands. If Terminal says the file does not exist, check that both bundles are in the exact folder above; do not broaden the commands to your whole plug-in folder. If the quarantine attribute is already absent, that step is unnecessary. If the download's checksum or the bundle signature fails verification, download a fresh copy rather than assuming it is only a quarantine warning.

### Verify the download or remove the plug-ins

For an optional checksum check, keep the ZIP and `SHA256SUMS.txt` in the same folder, open Terminal in that folder, and run:

```sh
shasum -a 256 -c SHA256SUMS.txt
```

To check the installed bundle signatures, run:

```sh
codesign --verify --strict "$HOME/Library/Audio/Plug-Ins/CLAP/VoltMaster Note FX.clap"
codesign --verify --strict "$HOME/Library/Audio/Plug-Ins/CLAP/VoltMaster Listener.clap"
```

Successful signature verification prints no output. This verifies the ad-hoc signature, not notarisation or developer identity. To uninstall, quit Bitwig and move those two `.clap` bundles to the Trash. No system-wide security settings need changing.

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
