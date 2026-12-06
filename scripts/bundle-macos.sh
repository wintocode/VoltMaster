#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case "${1:-probe}" in
    probe) bundle='target/dist/VoltMaster Routing Probe.clap'
        package=voltmaster-plugin
        library=libvoltmaster_plugin.dylib
        executable=VoltMasterRoutingProbe
        plist=packaging/macos/Info.plist ;;
    instrument) bundle='target/dist/VoltMaster.clap'
        package=voltmaster-instrument
        library=libvoltmaster_instrument.dylib
        executable=VoltMaster
        plist=packaging/macos/VoltMaster-Info.plist ;;
    note-fx) bundle='target/dist/VoltMaster Note FX.clap'
        package=voltmaster-note-fx
        library=libvoltmaster_note_fx.dylib
        executable=VoltMasterNoteFX
        plist=packaging/macos/VoltMaster-NoteFX-Info.plist ;;
    listener) bundle='target/dist/VoltMaster Listener.clap'
        package=voltmaster-listener
        library=libvoltmaster_listener.dylib
        executable=VoltMasterListener
        plist=packaging/macos/VoltMaster-Listener-Info.plist ;;
    *) echo 'Usage: bundle-macos.sh [probe|instrument|note-fx|listener]' >&2; exit 2 ;;
esac
rust_library_notice="$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html"
if [ ! -r "$rust_library_notice" ]; then
    printf '%s\n' "Missing Rust library notices at $rust_library_notice. Install the rust-docs component for the active toolchain and rebuild." >&2
    exit 1
fi
cargo build --package "$package" --release --locked --target-dir target
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m 755 "target/release/$library" "$bundle/Contents/MacOS/$executable"
install -m 644 "$plist" "$bundle/Contents/Info.plist"
install -m 644 LICENSE THIRD_PARTY_NOTICES.md "$bundle/Contents/Resources/"
install -m 644 "$rust_library_notice" "$bundle/Contents/Resources/Rust-library-notices.html"
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"
printf '%s\n' "$bundle"
