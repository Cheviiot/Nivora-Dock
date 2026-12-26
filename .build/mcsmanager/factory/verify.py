"""Check both release variants, including the generated client sync boundary."""
import json
import sys
from pathlib import Path
from zipfile import ZipFile

from build import MODS, build

jars, output = map(Path, sys.argv[1:])
assert len({m["file"] for m in MODS}) == len(MODS)
for mod in MODS:
    assert Path(mod["file"]).name == mod["file"]
    assert mod["url"].startswith("https://cdn.modrinth.com/data/")
    assert mod["side"] in {"client", "server", "both"}
    assert len(bytes.fromhex(mod["hashes"]["sha512"])) == 64

for offline in (False, True):
    root = output / ("offline" if offline else "default")
    build(jars, root, False, "mc.example.org", offline)
    with ZipFile(root/"Foundry-server.zip") as server:
        assert not server.testzip()
        assert server.read("eula.txt") == b"eula=false\n"
        assert ("config/SimpleLogin/config.yml" in server.namelist()) == offline
        props = server.read("server.properties").decode().splitlines()
        for key in ("white-list", "enforce-whitelist", "online-mode", "enforce-secure-profile"):
            assert key + "=" + str(not offline).lower() in props
        shared = json.loads(server.read("automodpack/automodpack-server.json"))
        assert set(shared["syncedFiles"]) == {
            "/mods/"+m["file"] for m in MODS if m["side"] == "both" and m["name"] != "automodpack"
        }
        assert shared["validateSecrets"] and not shared["disableInternalTLS"]
        recipes = [json.loads(server.read(p)) for p in server.namelist() if "/recipe/" in p]
        assert len(recipes) == 15
        assert sum(m["type"] == "sophisticatedbackpacks:backpack_upgrade" for m in recipes) == 5
        assert sum("/advancement/" in p for p in server.namelist()) == 17
    with ZipFile(root/"Foundry-client.mrpack") as client:
        assert not client.testzip()
        assert b"mc.example.org" in client.read("overrides/servers.dat")
        files = json.loads(client.read("modrinth.index.json"))["files"]
        assert len(files) == 1 and files[0]["path"].startswith("mods/automodpack-")
print("Foundry preset checks passed")
