use axum::Json;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use ochag_server::{AppState, router};
use ochag_store::Store;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

#[derive(Clone)]
struct MockForgejo {
    created_issues: Arc<Mutex<Vec<Value>>>,
    created_comments: Arc<Mutex<Vec<Value>>>,
    created_orgs: Arc<Mutex<Vec<Value>>>,
    created_repos: Arc<Mutex<Vec<Value>>>,
    ops: Arc<Mutex<Vec<String>>>,
}

async fn mock_forgejo(
    State(mock): State<MockForgejo>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    let authorized = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("Basic "));
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let path = uri.path();
    let repo = json!({
        "id": 1, "name": "sota", "full_name": "cheviiot/sota",
        "owner": {"login": "cheviiot"}, "description": "Общая память агентов",
        "private": true, "fork": false, "archived": false, "empty": false,
        "default_branch": "main", "html_url": "https://git.navren.ru/cheviiot/sota",
        "clone_url": "https://git.navren.ru/cheviiot/sota.git",
        "ssh_url": "git@git.navren.ru:cheviiot/sota.git",
        "open_issues_count": 2, "open_pr_counter": 1, "stars_count": 3,
        "updated_at": "2026-12-26T10:00:00Z"
    });
    let issue = json!({
        "number": 4, "title": "Ускорить поиск", "state": "open",
        "html_url": "https://git.navren.ru/cheviiot/sota/issues/4",
        "comments": 1, "user": {"login": "cheviiot"},
        "labels": [{"name": "memory"}], "created_at": "2026-12-25T10:00:00Z",
        "updated_at": "2026-12-26T10:00:00Z"
    });
    let pull = json!({
        "number": 5, "title": "Rust MCP", "state": "open",
        "html_url": "https://git.navren.ru/cheviiot/sota/pulls/5",
        "comments": 0, "user": {"login": "cheviiot"}, "labels": [],
        "pull_request": {"merged": false}
    });
    match (method.as_str(), path) {
        ("GET", "/api/v1/user") => Ok(Json(json!({
            "login": "cheviiot", "full_name": "Александр", "email": "private@example.ru",
            "html_url": "https://git.navren.ru/cheviiot", "is_admin": true
        }))),
        ("GET", "/api/v1/user/repos") => {
            let page = uri.query().unwrap_or("").contains("page=2");
            if page {
                Ok(Json(json!([])))
            } else {
                Ok(Json(json!([repo])))
            }
        }
        ("GET", "/api/v1/repos/cheviiot/sota") => Ok(Json(repo)),
        ("GET", "/api/v1/repos/cheviiot/sota/issues") => Ok(Json(json!([issue]))),
        ("POST", "/api/v1/repos/cheviiot/sota/issues") => {
            let input: Value =
                serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
            let mut created = mock
                .created_issues
                .lock()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            created.push(input.clone());
            Ok(Json(json!({
                "number": 7, "title": input["title"], "state": "open",
                "html_url": "https://git.navren.ru/cheviiot/sota/issues/7",
                "body": input["body"], "user": {"login": "cheviiot"}, "labels": []
            })))
        }
        ("GET", "/api/v1/repos/cheviiot/sota/pulls") => Ok(Json(json!([pull]))),
        ("GET", "/api/v1/repos/cheviiot/sota/commits") => Ok(Json(json!([{
            "sha": "abcdef1234567890", "html_url": "https://git.navren.ru/cheviiot/sota/commit/abcdef",
            "commit": {"message": "Первый коммит\n\nподробности", "author": {"name": "Chev", "date": "2026-12-26T09:00:00Z"}}
        }]))),
        ("GET", "/api/v1/repos/cheviiot/sota/actions/tasks") => Ok(Json(json!({
            "workflow_runs": [{
                "id": 11, "run_number": 3, "name": "ci", "display_title": "Собрать Ansible",
                "status": "success", "conclusion": "success", "event": "push",
                "head_branch": "main", "head_sha": "abcdef1234567890",
                "html_url": "https://git.navren.ru/cheviiot/sota/actions/runs/3"
            }]
        }))),
        ("GET", "/api/v1/repos/cheviiot/sota/issues/1/comments") => Ok(Json(json!([]))),
        ("POST", "/api/v1/repos/cheviiot/sota/issues/1/comments") => {
            let input: Value =
                serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
            mock.created_comments
                .lock()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .push(input.clone());
            Ok(Json(
                json!({"id": 99, "body": input["body"], "html_url": "https://git.navren.ru/cheviiot/sota/issues/1#issuecomment-99"}),
            ))
        }
        ("GET", "/api/v1/repos/issues/search") => Ok(Json(json!([issue, pull]))),
        ("GET", "/api/v1/notifications") => Ok(Json(json!([{
            "id": 21, "unread": true,
            "subject": {"title": "Новый комментарий", "type": "Issue", "state": "open",
                        "url": "https://git.navren.ru/api/v1/repos/cheviiot/sota/issues/4",
                        "html_url": "https://git.navren.ru/cheviiot/sota/issues/4#issuecomment-1"},
            "repository": {"full_name": "cheviiot/sota"}, "updated_at": "2026-12-26T10:00:00Z"
        }]))),
        _ => {
            if method == Method::GET && path == "/api/v1/user/orgs" {
                return Ok(Json(
                    json!([{"id": 3, "username": "my-org", "full_name": "Моя организация", "description": "Тестовая", "visibility": "private"}]),
                ));
            }
            if method == Method::GET && path == "/api/v1/orgs/my-org" {
                return Ok(Json(
                    json!({"id": 3, "username": "my-org", "full_name": "Моя организация", "description": "Тестовая", "visibility": "private"}),
                ));
            }
            if method == Method::GET && path == "/api/v1/orgs/my-org/members" {
                return Ok(Json(
                    json!([{"login": "cheviiot", "full_name": "Александр"}]),
                ));
            }
            if method == Method::GET && path == "/api/v1/orgs/my-org/teams" {
                return Ok(Json(
                    json!([{"id": 5, "name": "devs", "permission": "write", "description": "Разработка"}]),
                ));
            }
            if method == Method::GET && path == "/api/v1/orgs/my-org/repos" {
                return Ok(Json(json!([repo])));
            }
            if method == Method::POST && path == "/api/v1/orgs" {
                let input: Value =
                    serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
                mock.created_orgs
                    .lock()
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                    .push(input.clone());
                return Ok(Json(
                    json!({"id": 4, "username": input["username"], "full_name": input.get("full_name").cloned().unwrap_or(json!("")), "description": input.get("description").cloned().unwrap_or(json!("")), "visibility": input.get("visibility").cloned().unwrap_or(json!("private"))}),
                ));
            }
            if (method == Method::PATCH && path == "/api/v1/orgs/my-org")
                || (method == Method::DELETE && path == "/api/v1/orgs/my-org")
                || (method == Method::POST && path == "/api/v1/orgs/my-org/rename")
            {
                if method != Method::PATCH {
                    let input: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("{} {} {}", method, path, input));
                } else {
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("{} {}", method, path));
                }
                return if method == Method::PATCH || method == Method::POST {
                    Ok(Json(
                        json!({"username": "my-org", "description": "обновлено"}),
                    ))
                } else {
                    Ok(Json(json!({"ok": true})))
                };
            }
            if path.starts_with("/api/v1/orgs/my-org/members/")
                || path.starts_with("/api/v1/teams/")
                || (path == "/api/v1/orgs/my-org/teams" && method == Method::POST)
            {
                if method == Method::POST && path.ends_with("/teams") {
                    let input: Value =
                        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
                    return Ok(Json(
                        json!({"id": 6, "name": input["name"], "permission": input["permission"], "description": input.get("description")}),
                    ));
                }
                if method != Method::GET {
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("{} {}", method, path));
                }
                return Ok(Json(json!({"ok": true})));
            }
            if method == Method::POST
                && (path == "/api/v1/user/repos"
                    || path.ends_with("/repos") && path.starts_with("/api/v1/orgs/"))
            {
                let input: Value =
                    serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
                let owner = if path == "/api/v1/user/repos" {
                    "cheviiot".to_owned()
                } else {
                    path.trim_start_matches("/api/v1/orgs/")
                        .trim_end_matches("/repos")
                        .to_owned()
                };
                let full_name = format!("{owner}/{}", input["name"].as_str().unwrap_or("repo"));
                mock.created_repos
                    .lock()
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                    .push(input.clone());
                return Ok(Json(json!({
                    "id": 9, "name": input["name"], "full_name": full_name, "owner": {"login": owner},
                    "description": input.get("description").cloned().unwrap_or(json!("")),
                    "private": input.get("private").cloned().unwrap_or(json!(true)),
                    "default_branch": input.get("default_branch").and_then(Value::as_str).unwrap_or("main"),
                    "html_url": format!("https://git.navren.ru/{full_name}"), "open_issues_count": 0, "open_pr_counter": 0
                })));
            }
            if path.starts_with("/api/v1/repos/") {
                if method == Method::GET && path.ends_with("/branches") {
                    return Ok(Json(
                        json!([{"name": "main", "protected": true, "commit": {"id": "abcdef1234567890", "message": "Старт"}}, {"name": "dev", "protected": false, "commit": {"id": "abcdef1234567890", "message": "Старт"}}]),
                    ));
                }
                if method == Method::POST && path.ends_with("/branches") {
                    let input: Value =
                        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
                    return Ok(Json(
                        json!({"name": input["new_branch_name"], "protected": false, "commit": {"id": "abcdef1234567890", "message": "Старт"}}),
                    ));
                }
                if method == Method::GET && path.ends_with("/collaborators") {
                    return Ok(Json(
                        json!([{"login": "helper", "full_name": "Помощник", "permissions": {"write": true}}]),
                    ));
                }
                if method == Method::GET
                    && !path.ends_with("/collaborators")
                    && path.contains("/collaborators/")
                {
                    return Ok(Json(json!({"ok": true})));
                }
                if method == Method::POST && path.ends_with("/transfer") {
                    let input: Value =
                        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("transfer {path} -> {}", input["new_owner"]));
                    return Ok(Json(json!({"ok": true})));
                }
                if method == Method::POST && path.ends_with("/forks") {
                    let input: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
                    let org = input["organization"].as_str().unwrap_or("cheviiot");
                    let name = input["name"].as_str().unwrap_or("sota");
                    return Ok(Json(
                        json!({"id": 10, "name": name, "full_name": format!("{org}/{name}"), "owner": {"login": org}, "default_branch": "main"}),
                    ));
                }
                if method == Method::PATCH {
                    let input: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("edit {path} {input}"));
                    let mut result = repo.clone();
                    if let Some(name) = input["name"].as_str() {
                        result["name"] = json!(name);
                        result["full_name"] = json!(format!("cheviiot/{name}"));
                    }
                    if let Some(desc) = input["description"].as_str() {
                        result["description"] = json!(desc);
                    }
                    return Ok(Json(result));
                }
                if method == Method::DELETE {
                    mock.ops
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                        .push(format!("delete {path}"));
                    return Ok(Json(json!({"ok": true})));
                }
            }
            if method == Method::PUT && path.contains("/collaborators/") {
                let input: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
                mock.ops
                    .lock()
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                    .push(format!("collab {path} {input}"));
                return Ok(Json(json!({"ok": true})));
            }
            Err(StatusCode::NOT_FOUND)
        }
    }
}

async fn start_mock_forgejo() -> (String, MockForgejo) {
    let mock = MockForgejo {
        created_issues: Arc::new(Mutex::new(Vec::new())),
        created_comments: Arc::new(Mutex::new(Vec::new())),
        created_orgs: Arc::new(Mutex::new(Vec::new())),
        created_repos: Arc::new(Mutex::new(Vec::new())),
        ops: Arc::new(Mutex::new(Vec::new())),
    };
    let app = Router::new()
        .fallback(mock_forgejo)
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{address}"), mock)
}

static NEXT: AtomicU64 = AtomicU64::new(0);

fn new_app() -> (Router, AppState, PathBuf) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "ochag-test-{}-{}-{}",
        std::process::id(),
        id,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(dir.join("ochag.db")).unwrap();
    let state = AppState::new(store, dir.clone());
    (router(state.clone()), state, dir)
}

async fn send_full(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: Option<Value>,
    peer: &str,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("host", "ochag.test:8095");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    for (name, value) in extra_headers {
        builder = builder.header(*name, *value);
    }
    let payload = body.map(|value| value.to_string()).unwrap_or_default();
    let mut request = builder.body(Body::from(payload)).unwrap();
    let ip: std::net::IpAddr = peer.parse().unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(ip, 40123)));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, value)
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    peer: &str,
) -> (StatusCode, Value) {
    let (status, _headers, value) = send_full(app, method, uri, token, &[], body, peer).await;
    (status, value)
}

async fn rpc(app: &Router, token: Option<&str>, body: Value, peer: &str) -> (StatusCode, Value) {
    send(app, Method::POST, "/mcp", token, Some(body), peer).await
}

fn tool_call(name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    })
}

fn good_memory(title: &str, what: &str) -> Value {
    json!({
        "title": title,
        "what": what,
        "why": "Так проще поддерживать точность памяти и проверять изменения.",
        "impact": "Проверено тестом на временной базе; откат — из истории ревизий.",
        "tags": ["Память", "тест"],
        "category": "decision",
        "project": "Sota"
    })
}

async fn enroll_ok(app: &Router, machine: &str) -> String {
    let (status, value) = rpc(
        app,
        None,
        tool_call(
            "ochag_enroll",
            json!({"machine": machine, "platform": "linux x86_64"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let result = &value["result"];
    assert_eq!(result["isError"], false, "{value}");
    result["structuredContent"]["data"]["token"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn anonymous_mcp_shows_only_public_tools_and_instructions() {
    let (app, _state, dir) = new_app();
    let (status, health) = send(&app, Method::GET, "/api/health", None, None, "127.0.0.1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["name"], "Очаг");
    assert_eq!(health["ok"], true);

    let (status, init) = rpc(
        &app,
        None,
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25", "clientInfo": {"name": "codex", "version": "1"}}
        }),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(init["result"]["serverInfo"]["name"], "ochag");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("ochag_enroll")
    );

    let (_, tools) = rpc(
        &app,
        None,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        "127.0.0.1",
    )
    .await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["ochag_discover", "ochag_enroll"]);

    let (status, standard) = rpc(
        &app,
        None,
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "resources/read",
            "params": {"uri": "ochag://memory-standard"}
        }),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        standard["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Одна запись — один атомарный факт")
    );

    let (status, value) = rpc(
        &app,
        None,
        tool_call(
            "memory_save",
            good_memory(
                "Запись без токена не должна сохраняться",
                "Анонимный клиент получает только инструменты discover и enroll.",
            ),
        ),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(value["error"].is_object(), "{value}");

    let (status, _) = rpc(
        &app,
        None,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn enrollment_is_private_and_token_opens_full_tools() {
    let (app, _state, dir) = new_app();

    let (status, value) = rpc(
        &app,
        None,
        tool_call("ochag_enroll", json!({"machine": "public-box"})),
        "8.8.8.8",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["result"]["isError"], true);
    assert_eq!(
        value["result"]["structuredContent"]["error"]["code"],
        "enroll_forbidden"
    );

    let (status, value) = rpc(
        &app,
        None,
        tool_call(
            "ochag_enroll",
            json!({"machine": "icebook", "hostname": "icebook", "platform": "linux x86_64"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let payload = &value["result"]["structuredContent"];
    assert_eq!(payload["ok"], true, "{value}");
    let token = payload["data"]["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("ochag_"));
    assert_eq!(
        payload["data"]["config"]["opencode"]["mcp"]["servers"]["ochag"]["type"],
        "remote"
    );
    assert!(
        payload["data"]["config"]["codex"]
            .as_str()
            .unwrap()
            .contains("[mcp_servers.ochag]")
    );

    let (_, init) = rpc(
        &app,
        Some(&token),
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2099-01-01"}}),
        "100.104.216.12",
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("memory_context")
    );

    let (_, tools) = rpc(
        &app,
        Some(&token),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        "100.104.216.12",
    )
    .await;
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 13, "{}", tools.len());
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for expected in [
        "memory_save",
        "memory_search",
        "memory_context",
        "memory_archive_summary",
        "ochag_status",
    ] {
        assert!(names.contains(&expected), "нет {expected}");
    }
    let save = tools
        .iter()
        .find(|tool| tool["name"] == "memory_save")
        .unwrap();
    assert_eq!(save["inputSchema"]["additionalProperties"], false);
    assert_eq!(save["annotations"]["readOnlyHint"], false);

    let (_, status_result) = rpc(
        &app,
        Some(&token),
        tool_call("ochag_status", json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status_result["result"]["isError"], false);
    assert_eq!(
        status_result["result"]["structuredContent"]["agent"]["machine"],
        "icebook"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn enrollment_code_mode_and_invalid_config() {
    let (app, _state, dir) = new_app();
    std::fs::write(
        dir.join("enroll.json"),
        r#"{"mode":"code","code":"совпадает-только-верно"}"#,
    )
    .unwrap();
    let (_, value) = rpc(
        &app,
        None,
        tool_call(
            "ochag_enroll",
            json!({"machine": "icebook", "code": "неверно"}),
        ),
        "127.0.0.1",
    )
    .await;
    assert_eq!(value["result"]["isError"], true);
    assert_eq!(
        value["result"]["structuredContent"]["error"]["code"],
        "enroll_forbidden"
    );
    // A fresh app gets a fresh limiter only when state is new; here the failed attempt counts towards
    // the shared rate limit, so the correct code is checked on another state below.
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir2 = dir.join(format!("second-{id}"));
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::write(
        dir2.join("enroll.json"),
        r#"{"mode":"code","code":"верный-код"}"#,
    )
    .unwrap();
    let state2 = AppState::new(Store::open(dir2.join("ochag.db")).unwrap(), dir2.clone());
    let app2 = router(state2);
    let (_, value) = rpc(
        &app2,
        None,
        tool_call(
            "ochag_enroll",
            json!({"machine": "icebook", "code": "верный-код"}),
        ),
        "127.0.0.1",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");

    std::fs::write(dir2.join("enroll.json"), "не json").unwrap();
    let (status, value) = send(
        &app2,
        Method::POST,
        "/api/enroll",
        None,
        Some(json!({"machine": "icebook"})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(value["code"], "forbidden");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn memory_tools_validate_search_update_and_archive() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;

    let mut bad = good_memory(
        "Запись без причины должна быть отклонена",
        "Проверяем, что сервер не принимает решения без поля why.",
    );
    bad.as_object_mut().unwrap().remove("why");
    let (_, value) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", bad),
        "100.104.216.12",
    )
    .await;
    let result = &value["result"];
    assert_eq!(result["isError"], true);
    assert_eq!(
        result["structuredContent"]["error"]["code"],
        "invalid_memory"
    );
    let details = result["structuredContent"]["error"]["details"]
        .as_array()
        .unwrap();
    assert!(details.iter().any(|item| item["code"] == "why_required"));

    let first = good_memory(
        "Сборка клиента под Windows завершена",
        "Клиент собирается в контейнере и работает на Windows 11 без установленного Python.",
    );
    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", first),
        "100.104.216.12",
    )
    .await;
    assert_eq!(saved["result"]["isError"], false, "{saved}");
    let id = saved["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        saved["result"]["structuredContent"]["data"]["action"],
        "created"
    );
    assert_eq!(
        saved["result"]["structuredContent"]["agent"]["machine"],
        "icebook"
    );

    let (_, found) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_search",
            json!({"query": "сборки клиента", "project": "Sota"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(found["result"]["isError"], false);
    let items = found["result"]["structuredContent"]["data"]["items"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id);

    let (_, details) = rpc(
        &app,
        Some(&token),
        tool_call("memory_details", json!({"id": id[..8], "history": true})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        details["result"]["structuredContent"]["data"]["memory"]["id"],
        id
    );
    assert!(details["result"]["structuredContent"]["data"]["revisions"].is_array());

    let second = good_memory(
        "Сборка клиента под Windows завершена",
        "Клиент собирается в контейнере и работает на Windows 11 и Windows Server 2025.",
    );
    let (_, updated) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", second),
        "100.104.216.12",
    )
    .await;
    assert_eq!(updated["result"]["isError"], false, "{updated}");
    assert_eq!(
        updated["result"]["structuredContent"]["data"]["action"],
        "updated"
    );
    assert_eq!(updated["result"]["structuredContent"]["data"]["id"], id);

    let (_, context) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_context",
            json!({"project": "Sota", "query": "сборка клиента"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(context["result"]["isError"], false);
    assert_eq!(
        context["result"]["structuredContent"]["data"]["project"],
        "Sota"
    );

    let other = good_memory(
        "Доступ к серверу идёт через Tailscale",
        "Агенты подключаются к MCP по постоянному адресу Tailscale и токену машины.",
    );
    let (_, saved_other) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", other),
        "100.104.216.12",
    )
    .await;
    let other_id = saved_other["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let summary = json!({
        "title": "Проект Сот: итог переезда на Умбрел",
        "what": "Сервер Сот работает на Умбреле, а агенты подключаются через Tailscale по токену машины.",
        "why": "Проект переехал на новый сервер, старое оборудование выключено.",
        "impact": "Данные сохранены, доступ проверен; итог один на проект.",
        "category": "summary",
        "project": "Sota",
        "covers": [id, other_id]
    });
    let (_, archived) = rpc(
        &app,
        Some(&token),
        tool_call("memory_archive_summary", summary),
        "100.104.216.12",
    )
    .await;
    assert_eq!(archived["result"]["isError"], false, "{archived}");
    assert_eq!(
        archived["result"]["structuredContent"]["data"]["archived"],
        2
    );
    assert_eq!(
        archived["result"]["structuredContent"]["data"]["memory"]["category"],
        "summary"
    );

    let (_, search_after) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_search",
            json!({"query": "сборки клиента", "project": "Sota"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        search_after["result"]["structuredContent"]["data"]["count"], 0,
        "{search_after}"
    );

    let (_, overview) = send(
        &app,
        Method::GET,
        "/api/archive?project=Sota",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        overview["summaries"].as_array().unwrap().len(),
        1,
        "{overview}"
    );
    assert_eq!(
        overview["summaries"][0]["covers"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        overview["summaries"][0]["summary"]["archive_target"],
        serde_json::Value::Null
    );
    assert!(overview["by_kind"]["summary"].as_i64().unwrap() >= 2);

    let (_, restored) = rpc(
        &app,
        Some(&token),
        tool_call("memory_restore", json!({"id": id})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(restored["result"]["isError"], false, "{restored}");
    assert_eq!(
        restored["result"]["structuredContent"]["data"]["status"],
        "active"
    );
    let (_, overview_after) = send(
        &app,
        Method::GET,
        "/api/archive?project=Sota",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert!(
        overview_after["summaries"].as_array().unwrap().is_empty(),
        "{overview_after}"
    );
    assert!(overview_after["by_kind"]["invalidated"].as_i64().unwrap() >= 1);
    assert_eq!(overview_after["standalone"].as_array().unwrap().len(), 0);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn rules_are_assembled_per_machine_and_agent_and_edited_over_mcp() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;

    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "rules_edit",
            json!({"name": "common", "body": "## Общее\nПравило первое.", "note": "старт"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(saved["result"]["isError"], false, "{saved}");
    assert_eq!(
        saved["result"]["structuredContent"]["data"]["changed"],
        true
    );

    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "rules_edit",
            json!({"name": "machine:icebook", "body": "## Машина\nПравило машины."}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(saved["result"]["isError"], false, "{saved}");

    let (_, built) = rpc(
        &app,
        Some(&token),
        tool_call(
            "rules_build",
            json!({"host": "icebook", "agent": "opencode"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(built["result"]["isError"], false, "{built}");
    let data = &built["result"]["structuredContent"]["data"];
    let text = data["text"].as_str().unwrap();
    assert!(text.starts_with("<!-- agent-rules sha256:"));
    assert!(text.contains("Правило первое"));
    assert!(text.contains("## OpenCode"));
    assert!(!data["over_limit"].as_bool().unwrap());

    let (_, by_resource) = rpc(
        &app,
        Some(&token),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "resources/read",
            "params": {"uri": "ochag://rules/icebook/opencode"}
        }),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        by_resource["result"]["contents"][0]["text"]
            .as_str()
            .unwrap(),
        text
    );

    let (_, denied) = rpc(
        &app,
        None,
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "resources/read",
            "params": {"uri": "ochag://rules/icebook/opencode"}
        }),
        "100.104.216.12",
    )
    .await;
    assert!(denied["error"].is_object());

    let (_, overview) = rpc(
        &app,
        Some(&token),
        tool_call("rules_list", json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        overview["result"]["structuredContent"]["data"]["hosts"][0],
        "icebook"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn board_tracks_agents_sessions_notes_and_replies() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;

    let save = good_memory(
        "Память проекта нужна для канонического имени",
        "Запись создаёт проект Sota, чтобы доска привела имя проекта к существующему.",
    );
    let (_, _) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", save),
        "100.104.216.12",
    )
    .await;

    // OpenCode initializes an MCP session and sends its real session id in _meta.
    let (_, headers, _) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[],
        Some(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25", "clientInfo": {"name": "opencode-mcp", "version": "1.0"}}
        })),
        "100.104.216.12",
    )
    .await;
    let opencode_session = headers
        .get("mcp-session-id")
        .expect("заголовок сессии MCP")
        .to_str()
        .unwrap()
        .to_owned();

    let (_, headers, _) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[],
        Some(json!({
            "jsonrpc": "2.0", "id": 2, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25", "clientInfo": {"name": "codex-mcp-client", "version": "2.0"}}
        })),
        "100.104.216.12",
    )
    .await;
    let codex_session = headers
        .get("mcp-session-id")
        .expect("заголовок сессии MCP")
        .to_str()
        .unwrap()
        .to_owned();

    let opencode_call = json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {
            "name": "board_task",
            "arguments": {"task": "Пишу MCP-ядро Очага", "project": "sota"},
            "_meta": {"ai.opencode/sessionID": "ses-opencode-1"}
        }
    });
    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", opencode_session.as_str())],
        Some(opencode_call),
        "100.104.216.12",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");
    let opencode_agent = &value["result"]["structuredContent"]["data"];
    assert_eq!(opencode_agent["key"], "opencode-ses-opencode-1");
    assert_eq!(opencode_agent["project"], "Sota");

    let codex_call = tool_call("board_task", json!({"task": "Проверяю протокол MCP"}));
    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", codex_session.as_str())],
        Some(codex_call),
        "100.104.216.12",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");
    let codex_agent = &value["result"]["structuredContent"]["data"];
    assert_eq!(codex_agent["key"], format!("codex-{codex_session}"));

    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", opencode_session.as_str())],
        Some(json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "board_list", "arguments": {},
                "_meta": {"ai.opencode/sessionID": "ses-opencode-1"}
            }
        })),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        value["result"]["structuredContent"]["data"]["count"], 2,
        "{value}"
    );

    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", opencode_session.as_str())],
        Some(json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "board_send",
                "arguments": {"target": "codex", "text": "Проверь вывод board_list"},
                "_meta": {"ai.opencode/sessionID": "ses-opencode-1"}
            }
        })),
        "100.104.216.12",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");
    assert_eq!(
        value["result"]["structuredContent"]["data"]["target"]["key"],
        format!("codex-{codex_session}")
    );

    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", codex_session.as_str())],
        Some(tool_call("notes_take", json!({}))),
        "100.104.216.12",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");
    assert_eq!(
        value["result"]["structuredContent"]["data"]["notes"][0]["text"],
        "Проверь вывод board_list"
    );
    assert!(
        value["result"]["structuredContent"]["data"]["text"]
            .as_str()
            .unwrap()
            .contains("Записки от других агентов")
    );

    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", codex_session.as_str())],
        Some(tool_call(
            "board_reply",
            json!({"text": "Проверил, всё сходится"}),
        )),
        "100.104.216.12",
    )
    .await;
    assert_eq!(value["result"]["isError"], false, "{value}");

    let (_, _, value) = send_full(
        &app,
        Method::POST,
        "/mcp",
        Some(&token),
        &[("mcp-session-id", opencode_session.as_str())],
        Some(json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "notes_take", "arguments": {},
                "_meta": {"ai.opencode/sessionID": "ses-opencode-1"}
            }
        })),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        value["result"]["structuredContent"]["data"]["notes"][0]["text"],
        "Проверил, всё сходится"
    );

    let (status, board) = send(
        &app,
        Method::GET,
        "/api/board",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{board}");
    assert_eq!(board["count"], 2);

    let (status, sent) = send(
        &app,
        Method::POST,
        "/api/board/send",
        Some(&token),
        Some(json!({"target": "ses-opencode-1", "text": "Из REST"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let (status, taken) = send(
        &app,
        Method::POST,
        "/api/notes/take",
        Some(&token),
        Some(json!({"key": "opencode-ses-opencode-1"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{taken}");
    assert_eq!(taken["notes"][0]["text"], "Из REST");

    let _ = std::fs::remove_dir_all(dir);
}

const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4nGMAAQAABQABDQottAAAAABJRU5ErkJggg==";

#[tokio::test]
async fn apps_catalog_publishes_metadata_icons_and_rejects_launch_fields() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;
    let card = json!({
        "id": "caldera.example",
        "name": "Кальдера",
        "description": "Пример карточки",
        "project": "Ochag",
        "available": true,
        "unavailable_reason": "",
        "icon_png": PNG_1X1
    });
    let (_, published) = rpc(
        &app,
        Some(&token),
        tool_call("apps_publish", json!({"apps": [card]})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(published["result"]["isError"], false, "{published}");
    assert_eq!(published["result"]["structuredContent"]["data"]["count"], 1);

    let (_, listed) = rpc(
        &app,
        Some(&token),
        tool_call("apps_list", json!({"machine": "icebook"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(listed["result"]["isError"], false, "{listed}");
    let apps = listed["result"]["structuredContent"]["data"]["apps"]
        .as_array()
        .unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["id"], "caldera.example");
    assert_eq!(
        apps[0]["icon_url"],
        "/api/apps/icebook/caldera.example/icon"
    );

    let (status, icon) = send(
        &app,
        Method::GET,
        "/api/apps/icebook/caldera.example/icon",
        None,
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(icon.is_null());

    let mut bad = json!({
        "id": "bad.launch",
        "name": "Плохая",
        "description": "С командой",
        "project": "Ochag",
        "available": true,
        "unavailable_reason": "",
        "argv": ["sh", "-c", "id"]
    });
    let (_, rejected) = rpc(
        &app,
        Some(&token),
        tool_call("apps_publish", json!({"apps": [bad]})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    bad.as_object_mut().unwrap().remove("argv");

    let (status, rest_list) = send(
        &app,
        Method::GET,
        "/api/apps?machine=icebook",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest_list}");
    assert_eq!(rest_list["apps"][0]["name"], "Кальдера");

    let (status, result) = send(
        &app,
        Method::PUT,
        "/api/apps",
        Some(&token),
        Some(json!({"apps": []})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["count"], 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn eras_rename_feed_review_and_forgejo_endpoints() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;
    let first = good_memory(
        "Первая запись проекта для эпох и ленты",
        "Проверяет переименование проекта, эпохи, ленту событий и проверку записи.",
    );
    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call("memory_save", first),
        "100.104.216.12",
    )
    .await;
    let id = saved["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (status, feed) = send(
        &app,
        Method::GET,
        "/api/events/feed?limit=20",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    assert!(
        feed["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "memory.created")
    );
    assert!(
        feed["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "machine.enrolled")
    );

    let (status, era) = send(
        &app,
        Method::POST,
        "/api/eras",
        Some(&token),
        Some(
            json!({"project": "Sota", "name": "Запуск", "starts": "2026-01-01", "note": "начало"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{era}");
    let era_id = era["id"].as_i64().unwrap();
    let (_, eras) = send(
        &app,
        Method::GET,
        "/api/eras?project=Sota",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(eras["count"], 1);
    assert_eq!(eras["eras"][0]["name"], "Запуск");

    let (status, renamed) = send(
        &app,
        Method::POST,
        "/api/projects/Sota/rename",
        Some(&token),
        Some(json!({"to": "Ochag"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["moved"], 1);
    let (_, memory) = send(
        &app,
        Method::GET,
        &format!("/api/memory/{id}"),
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(memory["project"], "Ochag");
    let (_, eras_after) = send(
        &app,
        Method::GET,
        "/api/eras?project=Ochag",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(eras_after["count"], 1);
    let (status, deleted) = send(
        &app,
        Method::DELETE,
        &format!("/api/eras/{era_id}"),
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");

    let (status, archived) = send(
        &app,
        Method::POST,
        "/api/projects/Ochag/archive",
        Some(&token),
        Some(json!({"note": "закрыт"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{archived}");
    let (_, summary) = send(
        &app,
        Method::GET,
        "/api/projects/Ochag/summary",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(summary["status"], "archived");
    let (status, restored) = send(
        &app,
        Method::POST,
        "/api/projects/Ochag/restore",
        Some(&token),
        Some(json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");

    let (status, reviewed) = send(
        &app,
        Method::POST,
        "/api/memories/reviewed",
        Some(&token),
        Some(json!({"id": id, "note": "проверено"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reviewed}");
    assert_eq!(reviewed["id"], id);

    let (status, attention) = send(
        &app,
        Method::GET,
        "/api/attention?project=Ochag",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{attention}");
    assert!(attention["duplicates"].is_array());

    // Forgejo is not configured yet.
    let (_, status_missing) = send(
        &app,
        Method::GET,
        "/api/forgejo",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status_missing["configured"], false);
    let (code, _) = send(
        &app,
        Method::GET,
        "/api/forgejo/credentials",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);

    std::fs::write(
        dir.join("forgejo.json"),
        r#"{"url":"https://git.navren.ru","username":"cheviiot","password":"secret-value","user_name":"Chev","user_email":"c@example.ru"}"#,
    )
    .unwrap();
    let (status, headers, status_ok) = send_full(
        &app,
        Method::GET,
        "/api/forgejo",
        Some(&token),
        &[],
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status_ok}");
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
    assert_eq!(status_ok["configured"], true);
    assert!(status_ok.get("password").is_none());
    let (status, headers, creds) = send_full(
        &app,
        Method::GET,
        "/api/forgejo/credentials",
        Some(&token),
        &[],
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{creds}");
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
    assert_eq!(creds["password"], "secret-value");
    let (_, creds_anon) = send(
        &app,
        Method::GET,
        "/api/forgejo/credentials",
        None,
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(creds_anon["code"], "unauthorized");

    let (_, rejected) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_api", json!({"path": "../etc/passwd"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    let (_, no_reveal) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_credentials", json!({"reveal": false})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(no_reveal["result"]["isError"], true);
    let (_, reveal) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_credentials", json!({"reveal": true})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(reveal["result"]["isError"], false, "{reveal}");
    assert_eq!(
        reveal["result"]["structuredContent"]["data"]["password"],
        "secret-value"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn deep_forgejo_integration_uses_internal_api_and_maps_projects() {
    let (mock_url, mock) = start_mock_forgejo().await;
    let (app, _state, dir) = new_app();
    std::fs::write(
        dir.join("forgejo.json"),
        json!({
            "url": "https://git.navren.ru",
            "api_url": mock_url,
            "username": "cheviiot",
            "password": "secret-value",
            "user_name": "Александр",
            "user_email": "private@example.ru"
        })
        .to_string(),
    )
    .unwrap();
    let token = enroll_ok(&app, "icebook").await;
    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_save",
            good_memory(
                "Проект Соты связан с репозиторием Forgejo",
                "Карточка проекта Соты нужна, чтобы проверить сопоставление с репозиторием cheviiot/sota.",
            ),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(saved["result"]["isError"], false, "{saved}");

    let (status, overview) = send(
        &app,
        Method::GET,
        "/api/forgejo/overview",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    assert_eq!(overview["user"]["login"], "cheviiot");
    assert_eq!(overview["count"], 1);
    assert_eq!(overview["repos"][0]["full_name"], "cheviiot/sota");
    assert_eq!(overview["repos"][0]["project"], "Sota");
    assert_eq!(overview["matched_projects"], 1);

    let (status, detail) = send(
        &app,
        Method::GET,
        "/api/forgejo/repos/cheviiot/sota",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["repo"]["default_branch"], "main");
    assert_eq!(detail["project"], "Sota");
    assert_eq!(detail["issues"].as_array().unwrap().len(), 1);
    assert_eq!(detail["pulls"].as_array().unwrap().len(), 1);
    assert_eq!(detail["commits"][0]["sha"], "abcdef1234");
    assert_eq!(detail["commits"][0]["message"], "Первый коммит");
    assert_eq!(detail["actions"][0]["title"], "Собрать Ansible");
    assert_eq!(detail["actions"][0]["conclusion"], "success");

    let (status, issues) = send(
        &app,
        Method::GET,
        "/api/forgejo/issues?kind=all&state=open&limit=10",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issues}");
    assert_eq!(issues["count"], 2);

    let (status, created) = send(
        &app,
        Method::POST,
        "/api/forgejo/issues",
        Some(&token),
        Some(json!({"repo": "cheviiot/sota", "title": "Задача из веба", "body": "Текст"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["number"], 7);
    assert_eq!(mock.created_issues.lock().unwrap().len(), 1);
    assert_eq!(
        mock.created_issues.lock().unwrap()[0]["title"],
        "Задача из веба"
    );

    let (_, repo_tool) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_repos", json!({"query": "sota"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(repo_tool["result"]["isError"], false, "{repo_tool}");
    assert_eq!(
        repo_tool["result"]["structuredContent"]["data"]["matched_projects"],
        1
    );
    assert_eq!(
        repo_tool["result"]["structuredContent"]["data"]["repos"][0]["project"],
        "Sota"
    );

    let (_, single) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_repo", json!({"repo": "cheviiot/sota"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(single["result"]["isError"], false, "{single}");
    assert_eq!(
        single["result"]["structuredContent"]["data"]["issues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let (_, commented) = rpc(
        &app,
        Some(&token),
        tool_call(
            "forgejo_comment_issue",
            json!({"repo": "cheviiot/sota", "number": 1, "body": "Комментарий из MCP"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(commented["result"]["isError"], false, "{commented}");
    assert_eq!(mock.created_comments.lock().unwrap().len(), 1);

    let (_, notifications) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_notifications", json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(notifications["result"]["isError"], false, "{notifications}");
    assert_eq!(
        notifications["result"]["structuredContent"]["data"]["items"][0]["title"],
        "Новый комментарий"
    );

    let (status, summary) = send(
        &app,
        Method::GET,
        "/api/projects/Sota/summary",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["forgejo"]["full_name"], "cheviiot/sota");
    assert_eq!(
        summary["forgejo"]["html_url"],
        "https://git.navren.ru/cheviiot/sota"
    );

    let (_, denied) = rpc(
        &app,
        None,
        tool_call("forgejo_repos", json!({})),
        "100.104.216.12",
    )
    .await;
    assert!(denied["error"].is_object(), "{denied}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn forgejo_management_creates_transfers_and_deletes_repos_and_orgs() {
    let (mock_url, mock) = start_mock_forgejo().await;
    let (app, _state, dir) = new_app();
    std::fs::write(
        dir.join("forgejo.json"),
        json!({
            "url": "https://git.navren.ru",
            "api_url": mock_url,
            "username": "cheviiot",
            "password": "secret-value"
        })
        .to_string(),
    )
    .unwrap();
    let token = enroll_ok(&app, "icebook").await;

    let (status, orgs) = send(
        &app,
        Method::GET,
        "/api/forgejo/orgs",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{orgs}");
    assert_eq!(orgs["count"], 1);

    let (status, created_org) = send(
        &app,
        Method::POST,
        "/api/forgejo/orgs",
        Some(&token),
        Some(json!({"username": "new-org", "full_name": "Новая организация", "description": "Тест", "visibility": "private"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created_org}");
    assert_eq!(created_org["username"], "new-org");
    assert_eq!(mock.created_orgs.lock().unwrap().len(), 1);

    let (status, org) = send(
        &app,
        Method::GET,
        "/api/forgejo/orgs/my-org",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{org}");
    assert_eq!(org["members"].as_array().unwrap().len(), 1);
    assert_eq!(org["teams"].as_array().unwrap().len(), 1);
    assert_eq!(org["repos"][0]["full_name"], "cheviiot/sota");

    let (status, edited) = send(
        &app,
        Method::PATCH,
        "/api/forgejo/orgs/my-org",
        Some(&token),
        Some(json!({"description": "Новое описание", "visibility": "limited"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");

    let (status, renamed) = send(
        &app,
        Method::POST,
        "/api/forgejo/orgs/my-org/rename",
        Some(&token),
        Some(json!({"new_name": "renamed-org"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["to"], "renamed-org");

    let (status, team) = send(
        &app,
        Method::POST,
        "/api/forgejo/orgs/my-org/teams",
        Some(&token),
        Some(json!({"name": "ops", "permission": "admin"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{team}");
    assert_eq!(team["id"], 6);
    let (status, _) = send(
        &app,
        Method::PUT,
        "/api/forgejo/teams/5/members/cheviiot",
        Some(&token),
        Some(json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/api/forgejo/teams/5/members/cheviiot",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/api/forgejo/teams/6",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/api/forgejo/orgs/my-org/members/helper",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, created_repo) = send(
        &app,
        Method::POST,
        "/api/forgejo/repos",
        Some(&token),
        Some(json!({"name": "brand-new", "owner": "my-org", "description": "Новый"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created_repo}");
    assert_eq!(created_repo["repo"]["full_name"], "my-org/brand-new");
    assert_eq!(mock.created_repos.lock().unwrap().len(), 1);

    let (status, repo_edited) = send(
        &app,
        Method::PATCH,
        "/api/forgejo/repos/my-org/brand-new",
        Some(&token),
        Some(json!({"description": "Обновлён", "private": true})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repo_edited}");
    assert_eq!(repo_edited["description"], "Обновлён");

    let (status, transferred) = send(
        &app,
        Method::POST,
        "/api/forgejo/repos/my-org/brand-new/transfer",
        Some(&token),
        Some(json!({"new_owner": "renamed-org"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{transferred}");
    assert_eq!(transferred["new_owner"], "renamed-org");

    let (status, forked) = send(
        &app,
        Method::POST,
        "/api/forgejo/repos/cheviiot/sota/fork",
        Some(&token),
        Some(json!({"organization": "my-org", "name": "copy"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{forked}");
    assert_eq!(forked["full_name"], "my-org/copy");

    let (status, branch) = send(
        &app,
        Method::POST,
        "/api/forgejo/repos/cheviiot/sota/branches",
        Some(&token),
        Some(json!({"name": "feature/x", "from": "main"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{branch}");
    assert_eq!(branch["branch"]["name"], "feature/x");
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/api/forgejo/repos/cheviiot/sota/branches/feature%2Fx",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::PUT,
        "/api/forgejo/repos/cheviiot/sota/collaborators/helper",
        Some(&token),
        Some(json!({"permission": "write"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/api/forgejo/repos/cheviiot/sota/collaborators/helper",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Those same operations are available to agents through MCP.
    let (_, listed) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_orgs", json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(listed["result"]["isError"], false, "{listed}");
    assert_eq!(listed["result"]["structuredContent"]["data"]["count"], 1);
    let (_, made) = rpc(
        &app,
        Some(&token),
        tool_call(
            "forgejo_repo_create",
            json!({"name": "mcp-repo", "description": "через MCP"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(made["result"]["isError"], false, "{made}");
    assert_eq!(
        made["result"]["structuredContent"]["data"]["repo"]["full_name"],
        "cheviiot/mcp-repo"
    );
    assert_eq!(mock.created_repos.lock().unwrap().len(), 2);
    let (_, deleted) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_repo_delete", json!({"repo": "cheviiot/mcp-repo"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(deleted["result"]["isError"], false, "{deleted}");
    let (_, transferred_tool) = rpc(
        &app,
        Some(&token),
        tool_call(
            "forgejo_repo_transfer",
            json!({"repo": "cheviiot/sota", "new_owner": "my-org"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        transferred_tool["result"]["isError"], false,
        "{transferred_tool}"
    );
    let (_, branches) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_branches", json!({"repo": "cheviiot/sota"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(branches["result"]["isError"], false, "{branches}");
    assert_eq!(branches["result"]["structuredContent"]["data"]["count"], 2);
    let (_, bad) = rpc(
        &app,
        Some(&token),
        tool_call("forgejo_repo_delete", json!({"repo": "../etc"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    let ops = mock.ops.lock().unwrap();
    assert!(
        ops.iter()
            .any(|op| op == "transfer /api/v1/repos/cheviiot/sota/transfer -> \"my-org\""),
        "{ops:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn web_editing_tokens_hooks_and_reverts_work() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;

    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_save",
            good_memory(
                "Исходный заголовок записи для правки",
                "Исходная суть записи, которую затем изменят через веб-интерфейс.",
            ),
        ),
        "100.104.216.12",
    )
    .await;
    let id = saved["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (status, edited) = send(
        &app,
        Method::PATCH,
        &format!("/api/memories/{id}"),
        Some(&token),
        Some(json!({
            "title": "Изменённый заголовок записи через веб",
            "what": "Новая суть записи после редактирования в веб-центре Очага.",
            "tags": ["веб", "правка"]
        })),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["title"], "Изменённый заголовок записи через веб");
    assert_eq!(edited["tags"], json!(["веб", "правка"]));

    let (_, revisions) = send(
        &app,
        Method::GET,
        &format!("/api/memories/{id}/revisions"),
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    let revision_id = revisions["revisions"][0]["id"].as_i64().unwrap();
    let (status, reverted) = send(
        &app,
        Method::POST,
        &format!("/api/memories/{id}/revert"),
        Some(&token),
        Some(json!({"revision": revision_id})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reverted}");
    assert_eq!(reverted["title"], "Исходный заголовок записи для правки");

    let (status, archived) = send(
        &app,
        Method::POST,
        &format!("/api/memories/{id}/archive"),
        Some(&token),
        Some(json!({"reason": "проверка архива"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{archived}");
    assert_eq!(archived["status"], "archived");
    assert_eq!(archived["archive_reason"], "проверка архива");

    let (status, restored) = send(
        &app,
        Method::POST,
        &format!("/api/memories/{id}/restore"),
        Some(&token),
        Some(json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "active");

    let (status, machines) = send(
        &app,
        Method::GET,
        "/api/machines",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{machines}");
    assert!(
        machines["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "icebook")
    );

    let (status, created_token) = send(
        &app,
        Method::POST,
        "/api/tokens",
        Some(&token),
        Some(json!({"machine": "second-box", "scope": "admin", "note": "веб"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created_token}");
    let new_id = created_token["id"].as_i64().unwrap();
    assert!(
        created_token["token"]
            .as_str()
            .unwrap()
            .starts_with("ochag_")
    );
    let (_, tokens) = send(
        &app,
        Method::GET,
        "/api/tokens",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert!(
        tokens["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == new_id)
    );
    let (status, revoked) = send(
        &app,
        Method::DELETE,
        &format!("/api/tokens/{new_id}"),
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");
    assert_eq!(revoked["revoked"], true);

    let (status, hook) = send(
        &app,
        Method::POST,
        "/api/hook",
        Some(&token),
        Some(json!({
            "tool": "codex",
            "event": {
                "event": "UserPromptSubmit",
                "session_id": "thread-123",
                "cwd": "/home/cheviiot/Project/Tools/Sota",
                "prompt_full": "Сделать веб-правку памяти"
            }
        })),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{hook}");
    assert!(hook["context"].as_str().unwrap().contains("Доска Очага"));
    let (_, board) = send(
        &app,
        Method::GET,
        "/api/board",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert!(board["agents"].as_array().unwrap().iter().any(|a| {
        a["key"] == "codex-thread-123" && a["title"] == "Сделать веб-правку памяти"
    }));

    // New arbitrary rule parts (machine: и agent:) are accepted by the same API as the web form.
    let (status, _) = send(
        &app,
        Method::PUT,
        "/api/rules/agent:opencode",
        Some(&token),
        Some(json!({"body": "## OpenCode\nПравило из теста."})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn web_centre_assets_and_session_endpoints_are_served() {
    let (app, _state, dir) = new_app();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );
    let html = axum::body::to_bytes(response.into_body(), 500_000)
        .await
        .unwrap();
    let html = String::from_utf8(html.to_vec()).unwrap();
    assert!(html.contains("Очаг"));
    assert!(html.contains("/assets/app.js"));

    for (path, kind) in [
        ("/assets/style.css", "text/css"),
        ("/assets/app.js", "text/javascript"),
        ("/assets/icon.svg", "image/svg+xml"),
        ("/assets/fonts/golos-cyrillic.woff2", "font/woff2"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains(kind)
        );
        let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
            .await
            .unwrap();
        assert!(!bytes.is_empty());
    }
    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/assets/fonts/нет.woff2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let token = enroll_ok(&app, "icebook").await;
    let (status, me) = send(
        &app,
        Method::GET,
        "/api/me",
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["machine"], "icebook");
    assert_eq!(me["version"], env!("CARGO_PKG_VERSION"));

    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_save",
            good_memory(
                "Запись для проверки веб-эндпоинтов",
                "Проверяет выдачу ревизий и восстановление записи из архива через REST.",
            ),
        ),
        "100.104.216.12",
    )
    .await;
    let id = saved["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, revs) = send(
        &app,
        Method::GET,
        &format!("/api/memories/{id}/revisions"),
        Some(&token),
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{revs}");
    assert_eq!(revs["count"], 0);
    let (status, restored) = send(
        &app,
        Method::POST,
        &format!("/api/memories/{id}/restore"),
        Some(&token),
        Some(json!({})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "active");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn mcp_project_management_and_eras_tools() {
    let (app, _state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;
    let (_, saved) = rpc(
        &app,
        Some(&token),
        tool_call(
            "memory_save",
            good_memory(
                "Запись проекта для MCP-управления",
                "Проверяет переименование проекта, архив и эпохи через инструменты MCP.",
            ),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(saved["result"]["isError"], false, "{saved}");
    let id = saved["result"]["structuredContent"]["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (_, era) = rpc(
        &app,
        Some(&token),
        tool_call(
            "era_save",
            json!({"project": "Sota", "name": "Этап MCP", "starts": "2026-03-01", "note": "через MCP"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(era["result"]["isError"], false, "{era}");
    let era_id = era["result"]["structuredContent"]["data"]["id"]
        .as_i64()
        .unwrap();
    let (_, updated) = rpc(
        &app,
        Some(&token),
        tool_call(
            "era_save",
            json!({"id": era_id, "project": "Sota", "name": "Этап MCP обновлён", "starts": "2026-03-02"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(updated["result"]["structuredContent"]["data"]["id"], era_id);
    let (_, eras) = rpc(
        &app,
        Some(&token),
        tool_call("eras_list", json!({"project": "Sota"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(eras["result"]["structuredContent"]["data"]["count"], 1);
    assert_eq!(
        eras["result"]["structuredContent"]["data"]["eras"][0]["name"],
        "Этап MCP обновлён"
    );

    let (_, renamed) = rpc(
        &app,
        Some(&token),
        tool_call("project_rename", json!({"project": "Sota", "to": "Ochag"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(renamed["result"]["isError"], false, "{renamed}");
    assert_eq!(renamed["result"]["structuredContent"]["data"]["moved"], 1);
    let (_, detail) = rpc(
        &app,
        Some(&token),
        tool_call("memory_details", json!({"id": id})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        detail["result"]["structuredContent"]["data"]["memory"]["project"],
        "Ochag"
    );

    let (_, archived) = rpc(
        &app,
        Some(&token),
        tool_call(
            "project_archive",
            json!({"project": "Ochag", "note": "закрыт через MCP"}),
        ),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        archived["result"]["structuredContent"]["data"]["status"],
        "archived"
    );
    let (_, summary) = rpc(
        &app,
        Some(&token),
        tool_call("project_summary", json!({"project": "Ochag"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        summary["result"]["structuredContent"]["data"]["status"],
        "archived"
    );
    let (_, restored) = rpc(
        &app,
        Some(&token),
        tool_call("project_restore", json!({"project": "Ochag"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        restored["result"]["structuredContent"]["data"]["status"],
        "active"
    );
    let (_, cover) = rpc(
        &app,
        Some(&token),
        tool_call("project_cover", json!({"project": "Ochag"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(cover["result"]["structuredContent"]["data"]["count"], 1);

    let (_, deleted) = rpc(
        &app,
        Some(&token),
        tool_call("era_delete", json!({"id": era_id})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(
        deleted["result"]["structuredContent"]["data"]["deleted"],
        true
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn trusted_web_listener_authenticates_as_admin_without_token() {
    let (_, state, dir) = new_app();
    let state = state.with_web_access();
    let public = router(state.clone());
    let web = ochag_server::web_router(state.clone());
    let (status, _) = send(
        &public,
        Method::GET,
        "/api/me",
        None,
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, me) = send(&web, Method::GET, "/api/me", None, None, "100.104.216.12").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["machine"], "umbrel-web");
    assert_eq!(me["scope"], "admin");
    let (_, stats) = send(
        &web,
        Method::GET,
        "/api/stats",
        None,
        None,
        "100.104.216.12",
    )
    .await;
    assert_eq!(stats["total"], 0);
    let (status, created) = send(
        &web,
        Method::POST,
        "/api/tokens",
        None,
        Some(json!({"machine": "web-created", "scope": "agent"})),
        "100.104.216.12",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(created["token"].as_str().unwrap().starts_with("ochag_"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn forgejo_config_is_saved_by_admin_and_protected() {
    let (app, state, dir) = new_app();
    let agent = enroll_ok(&app, "icebook").await;
    let (_, admin) = state
        .store
        .create_token("adminbox", "admin", Some("test"))
        .unwrap();
    let payload = json!({
        "url": "https://git.example.test",
        "api_url": "http://forgejo_server_1:3000",
        "username": "owner",
        "password": "secret-token-value",
        "user_name": "Owner",
        "user_email": "owner@example.test"
    });
    let (status, _) = send(
        &app,
        Method::PUT,
        "/api/forgejo",
        Some(&agent),
        Some(payload.clone()),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(
        &app,
        Method::PUT,
        "/api/forgejo",
        Some(&admin),
        Some(json!({"url": "http://insecure.test", "username": "u", "password": "p"})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, saved) = send(
        &app,
        Method::PUT,
        "/api/forgejo",
        Some(&admin),
        Some(payload),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["configured"], true);
    assert_eq!(saved["username"], "owner");
    assert!(saved.get("password").is_none());
    let (status, creds) = send(
        &app,
        Method::GET,
        "/api/forgejo/credentials",
        Some(&admin),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{creds}");
    assert_eq!(creds["password"], "secret-token-value");
    let path = dir.join("forgejo.json");
    assert!(path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let (_, settings) = send(
        &app,
        Method::GET,
        "/api/forgejo",
        Some(&agent),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(settings["configured"], true);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn rest_summary_projects_eras_export_import_and_sse_work() {
    let (app, state, dir) = new_app();
    let token = enroll_ok(&app, "icebook").await;
    let (_, admin) = state
        .store
        .create_token("adminbox", "admin", Some("test"))
        .unwrap();

    for (title, what) in [
        (
            "Первое решение для свёртки проекта в итог",
            "Проект хранит решения отдельными записями до закрытия этапа.",
        ),
        (
            "Второе решение для свёртки проекта в итог",
            "Итоговый пост архива собирает закрытые записи в один связный вывод.",
        ),
    ] {
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/memory/save",
            Some(&token),
            Some(good_memory(title, what)),
            "127.0.0.1",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    let (status, cover) = send(
        &app,
        Method::GET,
        "/api/projects/Sota/cover",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cover}");
    assert_eq!(cover["count"], 2);
    let covers: Vec<String> = cover["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();

    let (status, summary) = send(
        &app,
        Method::POST,
        "/api/memory/archive_summary",
        Some(&token),
        Some(json!({
            "title": "Проект Sota: итог проверки архива через REST",
            "what": "Проект Sota сведён в один итог архива, исходные записи сохранены в истории и архиве.",
            "why": "Этап закрыт: решения больше не нужно держать отдельными активными карточками.",
            "impact": "Проверено REST-тестом: итог создан, исходники ушли в архив и восстанавливаются.",
            "tags": ["итог", "rest"],
            "category": "summary",
            "project": "Sota",
            "covers": covers
        })),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["archived"], 2);
    let summary_id = summary["id"].as_str().unwrap().to_owned();

    let (_, active) = send(
        &app,
        Method::GET,
        "/api/memories?project=Sota&status=active",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(active["total"], 1);
    assert_eq!(active["items"][0]["category"], "summary");

    let (_, detail) = send(
        &app,
        Method::GET,
        &format!("/api/memory/{summary_id}"),
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(detail["category"], "summary");
    assert_eq!(detail["extra"]["covers"].as_array().unwrap().len(), 2);

    let (status, archive) = send(
        &app,
        Method::GET,
        "/api/archive?project=Sota",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{archive}");
    assert_eq!(archive["summaries"][0]["summary"]["id"], summary_id);

    let (status, restored) = send(
        &app,
        Method::POST,
        &format!("/api/memories/{}/restore", covers[0]),
        Some(&token),
        Some(json!({})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "active");
    let (_, invalidated) = send(
        &app,
        Method::GET,
        &format!("/api/memory/{summary_id}"),
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(invalidated["status"], "archived");
    assert_eq!(invalidated["archive_kind"], "invalidated");

    let (status, era) = send(
        &app,
        Method::POST,
        "/api/eras",
        Some(&token),
        Some(json!({
            "project": "Sota",
            "name": "Этап REST",
            "starts": "2026-02-01",
            "note": "проверка эпох"
        })),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{era}");
    let era_id = era["id"].as_i64().unwrap();
    let (_, eras) = send(
        &app,
        Method::GET,
        "/api/eras?project=Sota",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(eras["count"], 1);
    let (status, deleted) = send(
        &app,
        Method::DELETE,
        &format!("/api/eras/{era_id}"),
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert_eq!(deleted["deleted"], true);

    let (status, exported) = send(
        &app,
        Method::GET,
        "/api/export",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(exported["format"], "ochag-export-2");
    assert_eq!(exported["memories"].as_array().unwrap().len(), 3);
    let mut payload = exported.clone();
    payload["memories"].as_array_mut().unwrap().push(json!({
        "id": "11111111-2222-3333-4444-555555555555",
        "title": "Импортированная запись из REST-теста",
        "what": "Запись перенесена из JSON-экспорта и доступна после импорта.",
        "project": "Imported",
        "category": "learning",
        "status": "active"
    }));
    let (status, _) = send(
        &app,
        Method::POST,
        "/api/import",
        Some(&token),
        Some(payload.clone()),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, imported) = send(
        &app,
        Method::POST,
        "/api/import",
        Some(&admin),
        Some(payload),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    assert_eq!(imported["imported"], 1);
    let (status, _) = send(
        &app,
        Method::GET,
        "/api/memory/11111111-2222-3333-4444-555555555555",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(&app, Method::GET, "/api/events", None, None, "127.0.0.1").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let mut request = Request::builder()
        .method(Method::GET)
        .uri("/api/events")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        "127.0.0.1".parse().unwrap(),
        40123,
    )));
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );
    assert_eq!(response.headers().get("cache-control").unwrap(), "no-cache");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn rest_api_requires_bearer_and_works_with_one() {
    let (app, _state, dir) = new_app();
    let (status, value) = send(
        &app,
        Method::POST,
        "/api/enroll",
        None,
        Some(json!({"machine": "icebook", "platform": "linux"})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let token = value["token"].as_str().unwrap().to_owned();
    assert!(value["config"]["opencode"].is_object());

    let (status, _) = send(&app, Method::GET, "/api/stats", None, None, "127.0.0.1").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = send(
        &app,
        Method::POST,
        "/api/memory/save",
        Some(&token),
        Some(good_memory(
            "Запись через REST сохраняется так же строго",
            "REST использует тот же стандарт памяти и ту же валидацию, что и MCP.",
        )),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["action"], "created");

    let (status, found) = send(
        &app,
        Method::POST,
        "/api/memory/search",
        Some(&token),
        Some(json!({"query": "REST строго", "project": "Sota"})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["count"], 1);

    let (status, list) = send(
        &app,
        Method::GET,
        "/api/memories?project=Sota&status=active",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["total"], 1);

    let (status, stats) = send(
        &app,
        Method::GET,
        "/api/stats",
        Some(&token),
        None,
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stats["total"], 1);

    let (status, denied) = send(
        &app,
        Method::POST,
        "/api/memory/search",
        Some("ochag_wrong"),
        Some(json!({"query": "что угодно"})),
        "127.0.0.1",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(denied["code"], "unauthorized");

    let _ = std::fs::remove_dir_all(dir);
}
