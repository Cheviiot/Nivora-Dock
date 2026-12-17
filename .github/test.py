from package import render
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
    cli = home / "opencode-gateway"
    cli.write_text('#!/bin/sh\ntest "$PWD" = "$HOME/Projects"\n')
    cli.chmod(0o700)
    env = {"HOME": work, "PATH": work + ":" + os.environ["PATH"]}
    script = (src / "start.sh").read_text().replace("/opt/nivora", str(src))
    def run():
        return subprocess.run(["sh", "-c", script], env=env, capture_output=True)
    assert run().returncode != 0
    env["SETUP_KEY"] = "test"
    assert run().returncode == 0
    cfg = home / ".config/opencode"
    assert not (cfg / "AGENTS.md").exists()
    assert (cfg / "opencode.json").read_bytes() == (src / "opencode.json").read_bytes()
    for name in ("AGENTS.md", "opencode.json"):
        (cfg / name).write_text("custom")
    assert run().returncode == 0
    assert all(p.read_text() == "custom" for p in cfg.iterdir())
print("Startup, preservation, XML, JSON and shell checks passed")
mcp = json.loads((src / "opencode.json").read_text())["mcp"]["servers"]
assert mcp["playwright"]["command"][0] in (src / "smoke.sh").read_text().replace(";", " ").split()


with tempfile.TemporaryDirectory() as work:
    target = Path(work) / "nivora-opencode"
    for invalid in ("latest", "sha256:123", "sha256:" + "z" * 64, "sha256:" + "0" * 64 + "\n"):
        try:
            render(invalid, target)
        except ValueError:
            assert not target.exists()
        else:
            raise AssertionError(invalid)
    digest = "sha256:" + "a" * 64
    render(digest, target)
    compose = (target / "docker-compose.yml").read_text()
    assert "ghcr.io/cheviiot/nivora-opencode@" + digest in compose
    assert "IMAGE_DIGEST" not in compose
    assert (target / "data/home/.gitkeep").exists()
    assert "id: nivora-opencode" in (target / "umbrel-app.yml").read_text()
    try:
        render(digest, target)
    except FileExistsError:
        pass
    else:
        raise AssertionError("Overwrote package")
print("Package checks passed")
