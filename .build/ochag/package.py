"""Render a candidate Nivora Dock package only after obtaining the image digest."""
from pathlib import Path
import re
import sys

SOURCE = Path(__file__).resolve().parent / "package"


def render(digest: str, target: Path):
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        raise ValueError("Immutable SHA-256 digest required")
    compose = (SOURCE / "docker-compose.yml.in").read_text()
    manifest = (SOURCE / "umbrel-app.yml.in").read_text()
    if compose.count("sha256:IMAGE_DIGEST") != 1:
        raise ValueError("Expected one image placeholder")
    version = re.search(r'(?m)^version: "([^"]+)"$', manifest)
    if not version:
        raise ValueError("Manifest version is required")
    target.mkdir(parents=True, exist_ok=False)
    (target / "docker-compose.yml").write_text(compose.replace("sha256:IMAGE_DIGEST", digest))
    (target / "umbrel-app.yml").write_text(manifest)
    (target / "README.md").write_text((SOURCE / "README.md.in").read_text())
    (target / "icon.svg").write_text((SOURCE.parent / "icon.svg").read_text())
    data = target / "data"
    data.mkdir(parents=True)
    (data / ".gitkeep").touch()


if __name__ == "__main__":
    render(sys.argv[1], Path(sys.argv[2]) / "nivora-ochag")
