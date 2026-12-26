"""Run against a fresh, isolated Compose project on the CI runner."""
from http.cookiejar import CookieJar
import json
import secrets
import subprocess
import time
from urllib.parse import urlencode
from urllib.request import build_opener, HTTPCookieProcessor, Request

base = "http://127.0.0.1:14100"
compose = ["docker", "compose", "-f", "nivora-mcsmanager/docker-compose.yml",
           "-f", ".build/mcsmanager/compose.test.yml"]
account = {"username": "storetest", "password": "Nv3" + secrets.token_hex(12)}


def call(client, endpoint, payload=None):
    body = json.dumps(payload).encode() if payload else None
    request = Request(base + "/api/" + endpoint, data=body,
                      headers={"Content-Type": "application/json", "Origin": base,
                               "X-Requested-With": "XMLHttpRequest"})
    with client.open(request, timeout=10) as response:
        return json.load(response)["data"]


def verify(first):
    client = build_opener(HTTPCookieProcessor(CookieJar()))
    for _ in range(60):
        try:
            state = call(client, "auth/status")
            break
        except OSError:
            time.sleep(2)
    else:
        raise RuntimeError("Panel not ready")
    assert state["isInstall"] == (not first)
    with client.open(base, timeout=10) as page:
        assert b"<html" in page.read().lower()
    if first:
        assert call(client, "auth/install", account) is True
        # Installation signs in automatically. Start a fresh session for the login token.
        client = build_opener(HTTPCookieProcessor(CookieJar()))
    token = call(client, "auth/login", account)
    assert isinstance(token, str) and token
    for _ in range(30):
        overview = call(client, "overview")
        if isinstance(overview, dict) and overview["remoteCount"]["available"] == 1:
            assert len(overview["remote"]) == 1
            node = overview["remote"][0]
            assert node["available"] and node["ip"] == "localhost"
            return client, token, node["uuid"]
        time.sleep(2)
    raise RuntimeError("Local daemon not connected")


client, token, node_id = verify(True)
for _ in range(45):
    if subprocess.run(compose + ["exec", "-T", "web", "test", "-s", "/opt/mcsmanager/web/data/market_cache.json"]).returncode == 0:
        break
    time.sleep(1)
else:
    raise RuntimeError("Market cache not created")
market = call(client, "instance/quick_install_list?token=" + token)
assert market["languages"] and any(p["language"] == "en_us" for p in market["packages"])
subprocess.run(compose + ["exec", "-T", "daemon", "node", "--version"], check=True)
params = urlencode({"daemonId": node_id, "token": token})
instance = call(client, "instance?" + params, {
    "nickname": "NivoraTest", "type": "minecraft/java", "startCommand": "java -version",
    "stopCommand": "stop", "processType": "general"
})
assert isinstance(instance, dict) and instance.get("instanceUuid")

subprocess.run(compose + ["exec", "-T", "daemon", "java", "-version"], check=True)
subprocess.run(compose + ["exec", "-T", "daemon", "sh", "-ec",
               "mkdir -p data/InstanceData && echo ok > data/InstanceData/.test"], check=True)
subprocess.run(compose + ["up", "-d", "--force-recreate", "web", "daemon"], check=True)
client, token, restored_id = verify(False)
assert restored_id == node_id
params = urlencode({"daemonId": node_id, "token": token, "uuid": instance["instanceUuid"]})
restored = call(client, "instance?" + params)
assert restored["instanceUuid"] == instance["instanceUuid"]
assert restored["config"]["nickname"] == "NivoraTest"
subprocess.run(compose + ["exec", "-T", "daemon", "grep", "-x", "ok", "data/InstanceData/.test"], check=True)
print("Panel login, daemon pairing, Java and persistent storage passed")
