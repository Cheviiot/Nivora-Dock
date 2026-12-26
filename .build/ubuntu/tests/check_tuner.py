"""Run only inside the disposable desktop, with a connected virtual monitor."""
import os
from pathlib import Path
import subprocess

pid = subprocess.check_output(["pgrep", "-xo", "gnome-shell"], text=True).strip()
for item in Path(f"/proc/{pid}/environ").read_bytes().split(b"\0"):
    key, _, value = item.partition(b"=")
    if key in (b"DBUS_SESSION_BUS_ADDRESS", b"WAYLAND_DISPLAY", b"XDG_RUNTIME_DIR", b"XDG_CURRENT_DESKTOP"):
        os.environb[key] = value
for page in ("display", "input", "session", "system", "about",
             "appearance", "input-pointer", "input-keyboard", "compositor"):
    result = subprocess.run(["tuner", "info", page], capture_output=True, text=True, timeout=20)
    print(result.stdout)
    if result.returncode or "Traceback" in result.stderr or page not in result.stdout:
        raise RuntimeError(result.stderr)
