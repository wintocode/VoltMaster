"""Install the two signed bench bundles on macOS without changing a loaded Mach-O image."""
import ctypes
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def install_pair():
    built = Path(__file__).resolve().parents[1] / "target/dist"
    installed = Path.home() / "Library/Audio/Plug-Ins/CLAP"
    installed.mkdir(parents=True, exist_ok=True)
    swap = ctypes.CDLL(None, use_errno=True).renamex_np
    swap.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    swap.restype = ctypes.c_int
    with tempfile.TemporaryDirectory(prefix=".voltmaster-install-", dir=installed.parent) as staging:
        for name in ("VoltMaster Note FX.clap", "VoltMaster Listener.clap"):
            fresh = Path(staging) / name
            destination = installed / name
            shutil.copytree(built / name, fresh)
            subprocess.run(["codesign", "--verify", "--strict", str(fresh)], check=True)
            if destination.exists():
                # Darwin RENAME_SWAP leaves the previous bundle in our staging directory.
                if swap(os.fsencode(fresh), os.fsencode(destination), 0x00000002):
                    raise OSError(ctypes.get_errno(), f"Could not exchange {name}")
            else:
                fresh.rename(destination)
            print(destination)


if __name__ == "__main__":
    install_pair()
