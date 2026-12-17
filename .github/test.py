import json
import os
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET

ET.parse(".github/assets/cover.svg")
src = Path(".build/opencode").resolve()
for name in ("start.sh", "desktop-test", "smoke.sh"):
    subprocess.run(["sh", "-n", src / name], check=True)
for path in src.glob("*.json"):
    json.loads(path.read_text())
with tempfile.TemporaryDirectory() as work:
    home = Path(work)
    cli = home / "opencode"
    cli.write_text('#!/bin/sh\ntest "$PWD" = "$HOME/Projects" && test "$1" = serve\n')
    cli.chmod(0o700)
    env = {"HOME": work, "PATH": work + ":" + os.environ["PATH"]}
    script = (src / "start.sh").read_text().replace("/opt/nivora", str(src))
    def run():
        return subprocess.run(["sh", "-c", script], env=env, capture_output=True)
    assert run().returncode != 0
    env["OPENCODE_PASSWORD"] = "test"
    assert run().returncode == 0
    cfg = home / ".config/opencode"
    for name in ("AGENTS.md", "opencode.json"):
        assert (cfg / name).read_bytes() == (src / name).read_bytes()
        (cfg / name).write_text("custom")
    assert run().returncode == 0
    assert all(p.read_text() == "custom" for p in cfg.iterdir())
print("Startup, preservation, XML, JSON and shell checks passed")
mcp = json.loads((src / "opencode.json").read_text())["mcp"]["servers"]
assert mcp["playwright"]["command"][0] in (src / "smoke.sh").read_text().replace(";", " ").split()
