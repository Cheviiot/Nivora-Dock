"""Render a staging package from the registry's multi-platform digest."""
from pathlib import Path
import re
import sys

source = Path(__file__).resolve().parents[1] / ".build/opencode"


def render(digest, target):
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        raise ValueError("Expected an immutable sha256 digest")
    compose = (source / "package/docker-compose.yml.in").read_text()
    manifest = (source / "package/umbrel-app.yml.in").read_text()
    if compose.count("sha256:IMAGE_DIGEST") != 1:
        raise ValueError("Expected one image placeholder")
    version = re.search(r'(?m)^version: "([^"]+)"$', manifest).group(1)
    cli_version = version.split("-")[0]
    if f"@opencode/cli@{cli_version} " not in (source / "Dockerfile").read_text():
        raise ValueError("CLI and manifest versions differ")
    target.mkdir(parents=True, exist_ok=False)
    (target / "docker-compose.yml").write_text(compose.replace("sha256:IMAGE_DIGEST", digest))
    (target / "umbrel-app.yml").write_text(manifest)
    home = target / "data/home"
    home.mkdir(parents=True)
    (home / ".gitkeep").touch()


if __name__ == "__main__":
    render(sys.argv[1], Path(sys.argv[2]) / "nivora-opencode")
