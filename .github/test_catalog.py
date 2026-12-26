"""Exercise broken packages without touching the working tree."""
from pathlib import Path
import shutil
import tempfile
import unittest

from catalog import check, read


class CatalogTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        source = Path(__file__).resolve().parents[1]
        for name in ("README.md", "umbrel-app-store.yml"):
            shutil.copy(source / name, self.root)
        for package in source.glob("nivora-*/umbrel-app.yml"):
            shutil.copytree(package.parent, self.root / package.parent.name)
        self.app = self.root / "nivora-opencode"
        self.manifest = self.app / "umbrel-app.yml"
        self.compose = self.app / "docker-compose.yml"

    def reject(self, path, old, new, error):
        content = path.read_text()
        self.assertIn(old, content)
        path.write_text(content.replace(old, new, 1))
        with self.assertRaisesRegex(ValueError, error):
            check(self.root)

    def test_port_collision(self):
        port = read(self.root / "nivora-mcphub/umbrel-app.yml")["port"]
        self.reject(self.manifest, f'port: {read(self.manifest)["port"]}', f"port: {port}", "collision")

    def test_duplicate(self):
        self.reject(self.manifest, "id:", "id: duplicate\nid:", "Duplicate YAML")

    def test_wrong_version(self):
        self.reject(self.manifest, "version:", "version: stale\nold:", "catalog version")

    def test_proxy(self):
        self.reject(self.compose, "APP_HOST:", "APP_HOST: missing\n      OLD:", "proxy target")

    def test_image(self):
        self.reject(self.compose, "@sha256:", ":latest-", "digest")

    def test_direct_port_collision(self):
        port = read(self.manifest)["port"]
        self.reject(self.root / "nivora-ubuntu/docker-compose.yml", "14389:3389",
                    f"{port}:3389", "published TCP port")

    def test_template_drift(self):
        target = self.root / ".build/opencode/package"
        target.mkdir(parents=True)
        shutil.copy(self.manifest, target / "umbrel-app.yml.in")
        shutil.copy(self.compose, target / "docker-compose.yml.in")
        self.reject(self.compose, "APP_PORT: 4096", "APP_PORT: 4097", "Compose differs")

    def test_extra_package(self):
        (self.root / "nivora-extra").mkdir()
        with self.assertRaisesRegex(ValueError, "catalog cards"):
            check(self.root)


if __name__ == "__main__":
    unittest.main()
