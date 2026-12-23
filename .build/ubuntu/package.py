"""Render a candidate only after obtaining the immutable image digest."""
from pathlib import Path
import re
import sys

def render(digest: str, target: Path):
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", digest):
        raise ValueError("Immutable SHA-256 digest required")
    source = Path(__file__).parent / "package"
    compose = (source / "docker-compose.yml.in").read_text()
    assert compose.count("sha256:IMAGE_DIGEST") == 3
    target.mkdir(parents=True, exist_ok=False)
    (target / "docker-compose.yml").write_text(compose.replace("sha256:IMAGE_DIGEST", digest))
    (target / "umbrel-app.yml").write_text((source / "umbrel-app.yml.in").read_text())
    for directory in ["home", "gateway"]:
        (target / "data" / directory).mkdir(parents=True)
        (target / "data" / directory / ".gitkeep").touch()

if __name__ == "__main__":
    render(sys.argv[1], Path(sys.argv[2]) / "nivora-ubuntu")
