"""Exercise the original MCPHub API and MCP transport from an external process."""
import json
import os
import subprocess
import time

import requests

base = os.getenv("MCPHUB_URL", "http://127.0.0.1:14098").rstrip("/")
password = os.environ["APP_PASSWORD"]
restart = json.loads(os.environ["MCPHUB_RESTART_COMMAND"])


def ready():
    for _ in range(90):
        try:
            if requests.get(base, timeout=3).status_code == 200:
                return
        except requests.RequestException:
            pass
        time.sleep(2)
    raise AssertionError("Web interface did not start")


def api(path, method="GET", payload=None, auth=None):
    r = requests.request(method, base + "/api/" + path, json=payload,
                         headers=auth or {}, timeout=120)
    assert r.ok, (path, r.status_code)
    result = r.json()
    assert result.get("success"), path
    return result


def login():
    return {"x-auth-token": api("auth/login", "POST",
            {"username": "admin", "password": password})["token"]}


def denied(path, headers=None, method="GET", payload=None):
    r = requests.request(method, base + path, headers=headers or {},
                         json=payload, timeout=15)
    assert r.status_code in (401, 403), (path, r.status_code)


init = {"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "nivora-external-smoke", "version": "1.0"}}}


def mcp_call_test(token, path="/mcp"):
    headers = {"Authorization": "Bearer " + token,
               "Accept": "application/json, text/event-stream"}
    endpoint = base + path

    def call(message):
        with requests.post(endpoint, headers=headers, json=message,
                           stream=True, timeout=60) as r:
            assert r.ok, (message["method"], r.status_code)
            if r.headers.get("Mcp-Session-Id"):
                headers["Mcp-Session-Id"] = r.headers["Mcp-Session-Id"]
            if "id" not in message:
                return None
            if "text/event-stream" in r.headers.get("Content-Type", ""):
                answer = next(json.loads(line[6:]) for line in r.iter_lines(decode_unicode=True)
                              if line.startswith("data: "))
            else:
                answer = r.json()
            assert "error" not in answer, message["method"]
            return answer["result"]

    result = call(init)
    headers["MCP-Protocol-Version"] = result["protocolVersion"]
    call({"jsonrpc": "2.0", "method": "notifications/initialized"})
    tools = call({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})["tools"]
    tool = next(t["name"] for t in tools if "get_current_time" in t["name"])
    result = call({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                   "params": {"name": tool, "arguments": {"timezone": "UTC"}}})
    assert not result.get("isError"), "Time tool returned an error"
    assert "UTC" in json.dumps(result), "Unexpected time tool response"


ready()
denied("/api/servers")
denied("/mcp", {"Accept": "application/json, text/event-stream"}, "POST", init)
auth = login()
print("Web UI, admin login and anonymous access denial passed", flush=True)

catalog = api("market/catalog?q=time&pageSize=20", auth=auth)["data"]
assert catalog["items"], "Registry list empty"
entry = api("market/catalog/modelcontextprotocol/servers--time", auth=auth)["data"]
install = entry["installations"]["uvx"]
assert install["command"] == "uvx" and install["args"][0] == "mcp-server-time"
# Same payload as the original Marketplace UI. Fill the required TZ placeholder.
config = {"type": "stdio", "command": install["command"],
          "args": [a.replace("${TZ}", "UTC") for a in install["args"]]}
api("servers", "POST", {"name": "time", "config": config}, auth)
print("Registry list, details and installation passed", flush=True)

# A personal key can expose just the chosen MCP server, without dashboard administration.
key = api("auth/keys", "POST", {"name": "smoke", "kind": "user", "owner": "admin",
          "accessType": "servers", "allowedServers": ["time"]}, auth)["data"]["token"]
denied("/api/servers", {"Authorization": "Bearer " + key})
def wait_for_tool(token):
    for _ in range(50):
        try:
            mcp_call_test(token)
            return
        except (AssertionError, StopIteration, requests.RequestException):
            time.sleep(3)
    mcp_call_test(token)


wait_for_tool(key)
print("External client: tools/list, tools/call, scoped bearer access passed", flush=True)

# Recreate rather than merely restart when using Docker Compose.
subprocess.run(restart, check=True)
ready()
api("servers", auth=auth)  # existing JWT must remain valid
login()
wait_for_tool(key)  # previously issued bearer key and installed server must survive
print("Persistent login, JWT, bearer key and MCP server passed", flush=True)
