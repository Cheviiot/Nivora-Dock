"""Exercise package rendering and reject invalid digests."""
from pathlib import Path
import tempfile

from package import render


def main():
    with tempfile.TemporaryDirectory() as work:
        target = Path(work) / "nivora-ochag"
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
        assert "ghcr.io/cheviiot/nivora-ochag@" + digest in compose
        assert "IMAGE_DIGEST" not in compose
        assert "14102:8080" in compose
        assert (target / "data/.gitkeep").exists()
        assert (target / "icon.svg").exists()
        assert (target / "README.md").read_text().startswith("[← Каталог Nivora Dock]")
        manifest = (target / "umbrel-app.yml").read_text()
        assert "id: nivora-ochag" in manifest
        assert "port: 14101" in manifest
        assert 'version: "0.1.0-3"' in manifest
        try:
            render(digest, target)
        except FileExistsError:
            pass
        else:
            raise AssertionError("Overwrote package")
    print("Package checks passed")


if __name__ == "__main__":
    main()
