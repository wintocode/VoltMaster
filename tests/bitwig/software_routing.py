"""Build the muted three-track starter. Insert a synth between each pair in Bitwig.

The native project under docs/validation/VoltMaster software routing already
includes the instruments. Bitwig 6.1.10 omits native devices on DAWproject import.
"""
from pathlib import Path
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED

def add(parent, tag, **attrs):
    return ET.SubElement(parent, tag, {key: str(value) for key, value in attrs.items()})


def make_project(destination):
    project = ET.Element("Project", version="1.0")
    add(project, "Application", name="Bitwig Studio", version="6.1.10")
    transport = add(project, "Transport")
    add(transport, "Tempo", id="tempo", unit="bpm", value="120")
    add(transport, "TimeSignature", id="meter", numerator=4, denominator=4)
    structure = add(project, "Structure")
    arrangement = add(project, "Arrangement", id="arr")
    lanes = add(arrangement, "Lanes", timeUnit="beats", id="lanes")
    states = {}
    for track_index, (title, key, mode) in enumerate([
        ("Held A4 bend", 69, 1), ("VoltMaster pair", 57, 2), ("VoltMaster pair", 64, 2)
    ]):
        track_id = f"track{track_index}"
        track = add(structure, "Track", id=track_id, contentType="notes", loaded="true", name=title)
        channel = add(track, "Channel", id=track_id+"out", role="regular", audioChannels=2, destination="masterOut")
        devices = add(channel, "Devices")
        for ident, name, role in [
            ("org.voltmaster.note-fx", "VoltMaster Note FX", "noteFX"),
            ("org.voltmaster.listener", "VoltMaster Listener", "audioFX")
        ]:
            element = add(devices, "ClapPlugin", deviceID=ident, deviceName=name, name=name, deviceRole=role, loaded="true", id=track_id+role)
            add(element, "Parameters")
            add(element, "Enabled", value="true", id=track_id+role+"on")
            path = f"plugins/{track_id}-{role}.clap-preset"
            ident_bytes = ident.encode("ascii")
            states[path] = b"clap" + len(ident_bytes).to_bytes(4, "big") + ident_bytes + b"VMRT" + bytes([mode if role=="noteFX" else 2])
            add(element, "State", path=path)
        add(channel, "Volume", unit="linear", value="1.0", id=track_id+"volume")
        clips = add(add(lanes, "Lanes", track=track_id, id=track_id+"lane"), "Clips", id=track_id+"clips")
        notes = add(add(clips, "Clip", time="0.0", duration="20.0", playStart="0.0", name=title), "Notes", id=track_id+"notes")
        add(notes, "Note", time="2.0", duration="14.0", channel=0, key=key, vel="0.8", rel="0.5")
    master = add(structure, "Track", id="master", contentType="audio notes", loaded="true", name="Master (silent)")
    bus = add(master, "Channel", id="masterOut", role="master", audioChannels=2)
    add(bus, "Mute", id="masterMute", value="true")
    add(bus, "Volume", id="masterGain", unit="linear", value="0.0")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(destination, "w", ZIP_DEFLATED) as archive:
        archive.writestr("project.xml", ET.tostring(project, encoding="utf-8", xml_declaration=True))
        archive.writestr("metadata.xml", "<MetaData><Title>VoltMaster software routing</Title></MetaData>")
        for name, payload in states.items():
            archive.writestr(name, payload)


if __name__ == "__main__":
    make_project(Path(sys.argv[1]))
