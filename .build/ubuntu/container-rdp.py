"""Disable the FUSE-backed RDP clipboard in an unprivileged container.

Apply to the distribution's source, failing closed if the expected upstream
code changes. Do not require SYS_ADMIN or an unconfined container.
"""
from pathlib import Path

source = Path("src/grd-session-rdp.c")
text = source.read_text()
old = "  if (WTSVirtualChannelManagerIsChannelJoined (vcm, CLIPRDR_SVC_CHANNEL_NAME))"
new = """  if (!g_getenv ("GRD_CONTAINER_DISABLE_CLIPBOARD") &&
      WTSVirtualChannelManagerIsChannelJoined (vcm, CLIPRDR_SVC_CHANNEL_NAME))"""
if text.count(old) != 1:
    raise SystemExit("GNOME RDP clipboard code changed; review the container patch")
source.write_text(text.replace(old, new))
