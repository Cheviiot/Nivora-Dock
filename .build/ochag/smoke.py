"""Exercise the Ochag image: clean database, MCP, embeddings and restart persistence."""
import argparse
import json
import sqlite3
import time
import urllib.error
import urllib.request
from pathlib import Path


def request(base, path, token=None, method="GET", body=None):
    data = json.dumps(body).encode() if body is not None else None
    headers = {"Accept": "application/json, text/event-stream"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = "Bearer " + token
    req = urllib.request.Request(base + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=40) as response:
            raw = response.read().decode()
            return response.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as error:
        raw = error.read().decode()
        try:
            parsed = json.loads(raw)
        except Exception:
            parsed = {"error": raw[:500]}
        return error.code, parsed


def rpc(base, token, method, params=None, request_id=1):
    status, data = request(
        base,
        "/mcp",
        token=token,
        method="POST",
        body={"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}},
    )
    assert status == 200, (status, data)
    return data


def tool(base, token, name, arguments, request_id=10):
    data = rpc(
        base,
        token,
        "tools/call",
        {"name": name, "arguments": arguments},
        request_id=request_id,
    )
    result = data.get("result", {})
    assert result.get("isError") is False, data
    return result.get("structuredContent", {}).get("data", {})


def wait_embedded(base, token, minimum, timeout=60):
    deadline = time.time() + timeout
    stats = {}
    while time.time() < deadline:
        status, stats = request(base, "/api/stats", token=token)
        assert status == 200, stats
        if stats.get("embedded", 0) >= minimum:
            return stats
        time.sleep(1)
    raise AssertionError(f"Embeddings were not computed in time: {stats}")


def phase_one(base, data_dir, token_file):
    status, health = request(base, "/api/health")
    assert status == 200 and health.get("ok") and health.get("semantic"), health
    assert health.get("model") == "multilingual-e5-small-int8-256", health

    status, enrolled = request(
        base,
        "/api/enroll",
        method="POST",
        body={"machine": "ci-smoke", "platform": "linux"},
    )
    assert status == 200, enrolled
    token = enrolled["token"]
    assert token.startswith("ochag_"), "Unexpected token prefix"
    token_file.write_text(token)
    token_file.chmod(0o600)

    init = rpc(
        base,
        token,
        "initialize",
        {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "nivora-smoke", "version": "1"},
        },
        1,
    )
    server = init["result"]["serverInfo"]
    assert server.get("name") == "ochag" and server.get("title") == "Очаг", server
    listed = rpc(base, token, "tools/list", {}, 2)["result"]["tools"]
    assert len(listed) >= 60, len(listed)
    assert {"project_rename", "era_save", "forgejo_repo"} <= {item["name"] for item in listed}

    saved = tool(
        base,
        token,
        "memory_save",
        {
            "title": "Проверка контейнера Очага: память и MCP",
            "what": "Контейнер принимает запись по MCP, считает эмбеддинг e5 и находит факт смысловым поиском.",
            "why": "Автоматическая проверка образа перед публикацией в Nivora Dock.",
            "impact": "Запись сохранена, вектор посчитан, поиск вернул её; повтор после перезапуска прошёл.",
            "category": "decision",
            "project": "Проверка",
            "tags": ["тест", "контейнер"],
        },
        10,
    )
    assert saved.get("id"), saved
    stats = wait_embedded(base, token, 1)
    assert stats.get("active") == 1 and stats.get("total") == 1, stats

    found = tool(
        base,
        token,
        "memory_search",
        {"query": "контейнер эмбеддинг", "project": "Проверка", "limit": 3},
        11,
    )
    assert found.get("count", 0) >= 1, found
    assert found["items"][0]["title"] == "Проверка контейнера Очага: память и MCP", found

    status, rules = request(base, "/api/rules", token=token)
    assert status == 200 and rules.get("parts") == [], rules
    status, saved_rule = request(
        base,
        "/api/rules/common",
        token=token,
        method="PUT",
        body={"body": "# Проверка правил Очага\n", "note": "ci-smoke"},
    )
    assert status == 200 and saved_rule.get("changed") is True, saved_rule
    status, saved_machine = request(
        base,
        "/api/rules/machine%3Aci",
        token=token,
        method="PUT",
        body={"body": "## CI\n- Проверка машинной части правил.\n", "note": "ci-smoke"},
    )
    assert status == 200 and saved_machine.get("changed") is True, saved_machine
    status, built = request(base, "/api/rules/build?host=ci&agent=codex", token=token)
    assert (
        status == 200
        and "Проверка правил Очага" in built.get("text", "")
        and "Проверка машинной части" in built.get("text", "")
    ), built

    db_path = data_dir / "ochag.db"
    assert db_path.is_file(), "Clean ochag.db was not created"
    con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        assert con.execute("PRAGMA user_version").fetchone()[0] == 1
        app_id = con.execute("PRAGMA application_id").fetchone()[0]
        assert app_id == 0x4F434847, hex(app_id)
        assert con.execute("SELECT count(*) FROM memories").fetchone()[0] == 1
    finally:
        con.close()
    deadline = time.time() + 15
    while time.time() < deadline:
        backups = sorted((data_dir / "backups").glob("ochag-*.db")) if (data_dir / "backups").is_dir() else []
        if backups:
            break
        time.sleep(1)
    assert backups, "Daily backup was not created"
    return token


def phase_two(base, data_dir, token_file):
    token = token_file.read_text().strip()
    status, me = request(base, "/api/me", token=token)
    assert status == 200 and me.get("machine") == "ci-smoke", me
    stats = wait_embedded(base, token, 1)
    assert stats.get("active") == 1 and stats.get("embedded") == 1, stats
    found = tool(
        base,
        token,
        "memory_search",
        {"query": "контейнер эмбеддинг", "project": "Проверка", "limit": 3},
        20,
    )
    assert found.get("count", 0) >= 1, found
    status, part = request(base, "/api/rules/common", token=token)
    assert status == 200 and "Проверка правил Очага" in part.get("body", ""), part
    assert (data_dir / "ochag.db").is_file()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://127.0.0.1:14102")
    parser.add_argument("--web-base", default="")
    parser.add_argument("--data-dir", required=True)
    parser.add_argument("--token-file", required=True)
    args = parser.parse_args()
    data_dir = Path(args.data_dir)
    token_file = Path(args.token_file)
    if args.web_base:
        status, _ = request(args.base, "/api/me")
        assert status == 401, "Public listener must require a bearer token"
        status, me = request(args.web_base, "/api/me")
        assert status == 200 and me.get("machine") == "umbrel-web" and me.get("scope") == "admin", me
        status, _ = request(args.web_base, "/api/stats")
        assert status == 200
    if token_file.exists() and token_file.read_text().strip():
        phase_two(args.base, data_dir, token_file)
        print("Ochag persistence check passed")
    else:
        phase_one(args.base, data_dir, token_file)
        print("Ochag clean database, MCP, embeddings and backup checks passed")


if __name__ == "__main__":
    main()
