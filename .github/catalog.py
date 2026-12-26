"""Validate published Umbrel packages independently of candidate builds."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile

import yaml


class UniqueLoader(yaml.SafeLoader):
    def construct_mapping(self, node, deep=False):
        result = super().construct_mapping(node, deep)
        if len(result) != len(node.value):
            raise ValueError(f"Duplicate YAML key near {node.start_mark}")
        return result


def read(path):
    return yaml.load(path.read_text(), Loader=UniqueLoader)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def check(root, compose=False):
    store = read(root / "umbrel-app-store.yml")
    prefix = store["id"] + "-"
    catalog = (root / "README.md").read_text()
    packages = {p for p in root.glob(prefix + "*") if p.is_dir()}
    packages.update(p.parent for p in root.glob("*/umbrel-app.yml"))
    cards = re.findall(r"<!-- package-card:([^ ]+) -->", catalog)
    require(packages and sorted(cards) == sorted(p.name for p in packages),
            "Missing, duplicate or obsolete catalog cards")
    require(re.search(r"<!-- package-count -->\s*<p[^>]*><strong>" + str(len(cards)) + r"\s", catalog),
            "Incorrect package count")
    ports = {}
    for folder in sorted(packages):
        app = folder.name
        manifest = read(folder / "umbrel-app.yml")
        require(app.startswith(prefix) and manifest["id"] == app and manifest["manifestVersion"] == 1,
                f"{app}: invalid id or manifestVersion")
        for field in ("name", "version", "category", "description", "icon", "tagline"):
            require(isinstance(manifest.get(field), str) and manifest[field].strip(), f"{app}: {field}")
        port = manifest["port"]
        require(type(port) is int and 0 < port < 65536 and port not in ports,
                f"{app}: invalid port {port} or collision with {ports.get(port)}")
        ports[port] = app
        version = manifest["version"]
        block = catalog.partition(f"<!-- package-meta:{app} -->")[2]
        meta, end, _ = block.partition(f"<!-- /package-meta:{app} -->")
        require(end and f"Версия <code>{version}</code>" in meta, f"{app}: catalog version")
        require((folder / "README.md").is_file() and f'href="{app}/README.md"' in catalog,
                f"{app}: README link")
        for url in [manifest["icon"], *manifest.get("gallery", [])]:
            base = "https://raw.githubusercontent.com/Cheviiot/Nivora-Dock/main/"
            if url.startswith(base):
                require((root / url[len(base):]).is_file(), f"{app}: missing {url}")
        path = folder / "docker-compose.yml"
        services = read(path)["services"]
        proxy = services["app_proxy"]["environment"]
        targets = [s for s in services if s != "app_proxy"]
        require(proxy["APP_HOST"] in [f"{app}_{s}_1" for s in targets]
                and 0 < int(proxy["APP_PORT"]) <= 65535, f"{app}: proxy target")
        for service in targets:
            image = services[service]["image"]
            require(re.fullmatch(r"[^\s@]+@sha256:[0-9a-f]{64}", image), f"{app}/{service}: digest")
            for volume in services[service].get("volumes", []):
                source = volume.split(":")[0]
                if source.startswith("${APP_DATA_DIR}/"):
                    data = folder / source.split("/", 1)[1]
                    require(data.is_dir() and data.resolve().is_relative_to(folder.resolve()),
                            f"{app}: missing or invalid mount {source}")
            for binding in services[service].get("ports", []):
                if isinstance(binding, dict):
                    published = binding.get("published")
                    protocol = binding.get("protocol", "tcp")
                else:
                    address, _, protocol = str(binding).partition("/")
                    parts = address.split(":")
                    published = parts[-2] if len(parts) > 1 else None
                if published is not None and protocol in ("", "tcp"):
                    host_port = int(published)
                    require(0 < host_port < 65536 and host_port not in ports,
                            f"{app}: published TCP port {host_port} collides with {ports.get(host_port)}")
                    ports[host_port] = app
        # A newer candidate may be under test while the previous version is live.
        templates = root / ".build" / app.removeprefix(prefix) / "package"
        template = templates / "umbrel-app.yml.in"
        if template.exists() and read(template)["version"] == version:
            require(template.read_bytes() == (folder / "umbrel-app.yml").read_bytes(),
                    f"{app}: manifest differs from released template")
            expected = (templates / "docker-compose.yml.in").read_text()
            digests = set(re.findall(r"ghcr[.]io/cheviiot/" + re.escape(app) + r"@(sha256:[a-f0-9]{64})",
                                      path.read_text()))
            require(len(digests) == 1 and expected.replace("sha256:IMAGE_DIGEST", digests.pop()) == path.read_text(),
                    f"{app}: Compose differs from released template")
        if compose:
            with tempfile.TemporaryDirectory() as tmp:
                override = Path(tmp) / "proxy.yml"
                override.write_text("services: {app_proxy: {image: test-proxy}}\n")
                subprocess.run(["docker", "compose", "-f", path, "-f", override, "config", "-q"],
                               env=dict(os.environ, APP_DATA_DIR=str(folder), APP_PASSWORD="test"), check=True)
        print(f"{app} {version} OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--compose", action="store_true")
    check(Path(__file__).resolve().parents[1], parser.parse_args().compose)
