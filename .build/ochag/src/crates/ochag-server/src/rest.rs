//! REST endpoints for the web centre, CLI clients and agents.

use crate::enroll::{self, EnrollRequest};
use crate::forgejo;
use crate::mcp::parse_save_input;
use crate::{AppState, Identity, NAME, PeerIp, VERSION};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{
    HeaderMap, StatusCode,
    header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH},
};
use axum::response::{IntoResponse, Response};
use ochag_core::{Category, MemoryInput};
use ochag_store::{
    ContextView, MemoryView, SaveOutcome, SearchOptions, StatsView, StoreError, Violation,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub enum ApiError {
    Unauthorized(String),
    Forbidden(String),
    BadRequest(String),
    NotFound(String),
    InvalidMemory(Vec<Violation>),
    Unavailable(String),
    Internal(String),
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthorized(_) => "unauthorized",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::BadRequest(_) => "bad_request",
            ApiError::NotFound(_) => "not_found",
            ApiError::InvalidMemory(_) => "invalid_memory",
            ApiError::Unavailable(_) => "unavailable",
            ApiError::Internal(_) => "internal",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ApiError::Unauthorized(message)
            | ApiError::Forbidden(message)
            | ApiError::BadRequest(message)
            | ApiError::NotFound(message)
            | ApiError::Unavailable(message)
            | ApiError::Internal(message) => message.clone(),
            ApiError::InvalidMemory(_) => "запись не прошла стандарт памяти".into(),
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::BadRequest(_) | ApiError::InvalidMemory(_) => StatusCode::BAD_REQUEST,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = json!({
            "ok": false,
            "error": self.message(),
            "code": self.code(),
        });
        if let ApiError::InvalidMemory(errors) = &self {
            body["violations"] = serde_json::to_value(errors).unwrap_or(Value::Null);
        }
        (self.status(), Json(body)).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(value: StoreError) -> Self {
        match value {
            StoreError::InvalidMemory(errors) => ApiError::InvalidMemory(errors),
            StoreError::Invalid(message) => ApiError::BadRequest(message),
            StoreError::NotFound(message) => ApiError::NotFound(message),
            StoreError::Db(error) => {
                eprintln!("ochag db error: {error}");
                ApiError::Internal("внутренняя ошибка базы данных".into())
            }
            StoreError::Json(error) => {
                eprintln!("ochag json error: {error}");
                ApiError::Internal("внутренняя ошибка данных".into())
            }
        }
    }
}

pub fn base_url(headers: &HeaderMap) -> String {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .unwrap_or("127.0.0.1:8080");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|v| *v == "https" || *v == "http")
        .unwrap_or("http");
    format!("{proto}://{host}")
}

pub fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Option<Identity>, ApiError> {
    let Some(raw) = headers.get(AUTHORIZATION) else {
        return Ok(None);
    };
    let raw = raw
        .to_str()
        .map_err(|_| ApiError::Unauthorized("неверный заголовок Authorization".into()))?;
    if !raw.to_ascii_lowercase().starts_with("bearer ") {
        return Err(ApiError::Unauthorized(
            "нужен заголовок Authorization: Bearer <токен>".into(),
        ));
    }
    let token = raw[7..].trim();
    if token.is_empty() {
        return Err(ApiError::Unauthorized("пустой токен".into()));
    }
    if state
        .web_token
        .as_deref()
        .is_some_and(|web_token| token == web_token)
    {
        return Ok(Some(Identity {
            machine: "umbrel-web".into(),
            scope: "admin".into(),
        }));
    }
    match state.store.check_token(token)? {
        Some(info) => Ok(Some(Identity {
            machine: info.machine,
            scope: info.scope,
        })),
        None => Err(ApiError::Unauthorized(
            "неверный или отозванный токен".into(),
        )),
    }
}

pub fn require_identity(state: &AppState, headers: &HeaderMap) -> Result<Identity, ApiError> {
    authenticate(state, headers)?.ok_or_else(|| ApiError::Unauthorized("нужен токен машины".into()))
}

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "name": NAME,
        "version": VERSION,
        "semantic": state.semantic(),
        "model": if state.semantic() { Some(ochag_core::EMBED_MODEL) } else { None },
    }))
}

pub async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let stats: StatsView = state.store.stats()?;
    Ok(Json(json!({
        "name": NAME,
        "version": VERSION,
        "machine": who.machine,
        "scope": who.scope,
        "semantic": state.semantic(),
        "model": if state.semantic() { Some(ochag_core::EMBED_MODEL) } else { None },
        "stats": stats,
        "standard": "ochag://memory-standard",
    })))
}

pub async fn discover(State(state): State<AppState>) -> Json<Value> {
    let mode = enroll::config(&state.data_dir);
    Json(json!({
        "name": NAME,
        "version": VERSION,
        "mcp": "/mcp",
        "enroll": "/api/enroll",
        "enroll_mode": mode.name(),
        "semantic": state.semantic(),
        "model": if state.semantic() { Some(ochag_core::EMBED_MODEL) } else { None },
        "resources": [
            {"uri": "ochag://memory-standard", "name": "Стандарт памяти Очага", "mimeType": "text/markdown"},
            {"uri": "ochag://guide", "name": "Как работать с Очагом", "mimeType": "text/markdown"}
        ]
    }))
}

pub async fn enroll(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: PeerIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let request: EnrollRequest = serde_json::from_value(body).map_err(|_| {
        ApiError::BadRequest("ожидаются поля machine, hostname, platform, code".into())
    })?;
    match enroll::perform_enroll(&state, peer.0, request, &base_url(&headers)) {
        Ok(response) => Ok(Json(serde_json::to_value(response).unwrap_or(Value::Null))),
        Err(error) => Err(match error {
            enroll::EnrollError::BadRequest(message) => ApiError::BadRequest(message),
            enroll::EnrollError::Forbidden(message) => ApiError::Forbidden(message),
            enroll::EnrollError::Internal(message) => ApiError::Internal(message),
        }),
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct SaveRequest {
    #[serde(flatten)]
    pub input: Value,
    #[serde(default)]
    pub supersedes: Option<String>,
}

pub async fn memory_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let (input, supersedes) = parse_save_input(&body).map_err(ApiError::BadRequest)?;
    let outcome = state.store.save(
        &input,
        supersedes.as_deref(),
        Some("agent"),
        Some(&who.machine),
    )?;
    Ok(Json(serde_json::to_value(outcome).unwrap_or(Value::Null)))
}

#[derive(Debug, Deserialize)]
pub struct SearchRequest {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub include_archived_projects: Option<bool>,
}

pub async fn memory_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let request: SearchRequest = serde_json::from_value(body)
        .map_err(|_| ApiError::BadRequest("ожидаются query, project, category, limit".into()))?;
    let options = SearchOptions {
        project: request.project.filter(|v| !v.is_empty()),
        category: request.category.filter(|v| !v.is_empty()),
        limit: request.limit.unwrap_or(5).clamp(1, 50),
        status: request.status.unwrap_or_else(|| "active".into()),
        include_archived_projects: request.include_archived_projects.unwrap_or(false),
    };
    let items = if options.status == "active" && !request.query.trim().is_empty() {
        let embedding = state.embed_query(&request.query);
        state
            .store
            .search_with_embedding(&request.query, embedding.as_deref(), &options)?
    } else {
        state.store.search(&request.query, &options)?
    };
    Ok(Json(json!({"items": items, "count": items.len()})))
}

#[derive(Debug, Deserialize)]
pub struct ContextRequest {
    pub project: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub token_budget: Option<usize>,
}

pub async fn memory_archive_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let (input, supersedes) = parse_save_input(&body).map_err(ApiError::BadRequest)?;
    if input.category != Some(Category::Summary) {
        return Err(ApiError::BadRequest(
            "итоговый пост архива должен иметь category = summary".into(),
        ));
    }
    let actor = format!("{} (api)", who.machine);
    let outcome = state.store.archive_summary(
        &input,
        supersedes.as_deref(),
        Some(&actor),
        Some(&who.machine),
    )?;
    Ok(Json(serde_json::to_value(outcome).unwrap_or(Value::Null)))
}

pub async fn memory_restore(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let actor = format!("{} (api)", who.machine);
    let memory = state.store.restore(&id, &actor)?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

pub async fn memory_revisions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let memory = state
        .store
        .get(&id, false)?
        .ok_or_else(|| ApiError::NotFound(format!("запись {id} не найдена")))?;
    let revisions = state.store.revisions(&memory.id)?;
    Ok(Json(json!({
        "id": memory.id,
        "revisions": revisions,
        "count": revisions.len(),
    })))
}

pub async fn memory_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let request: ContextRequest = serde_json::from_value(body)
        .map_err(|_| ApiError::BadRequest("нужен project и необязательный query".into()))?;
    let embedding = request
        .query
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .and_then(|query| state.embed_query(query));
    let context: ContextView = state.store.context_with_embedding(
        &request.project,
        request.query.as_deref(),
        request.limit.unwrap_or(10).clamp(1, 50),
        request.token_budget.unwrap_or(1200).clamp(200, 8000),
        embedding.as_deref(),
    )?;
    Ok(Json(serde_json::to_value(context).unwrap_or(Value::Null)))
}

pub async fn memory_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let touch = query
        .get("touch")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let memory: MemoryView = state
        .store
        .get(&id, touch)?
        .ok_or_else(|| ApiError::NotFound(format!("запись {id} не найдена")))?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

pub async fn memories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let status = query.status.unwrap_or_else(|| "active".into());
    let (total, items) = state.store.browse(
        query.project.as_deref().filter(|v| !v.is_empty()),
        query.category.as_deref().filter(|v| !v.is_empty()),
        &status,
        query.limit.unwrap_or(50).clamp(1, 200),
        query.offset.unwrap_or(0),
    )?;
    Ok(Json(json!({"total": total, "items": items})))
}

pub async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let stats: StatsView = state.store.stats()?;
    Ok(Json(serde_json::to_value(stats).unwrap_or(Value::Null)))
}

pub async fn projects(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let projects = state.store.projects()?;
    Ok(Json(json!({"projects": projects})))
}

pub async fn hook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let tool = body
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("codex")
        .to_owned();
    let event = body.get("event").cloned().unwrap_or_else(|| body.clone());
    let name = event
        .get("event")
        .or_else(|| event.get("hook_event_name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let session_id = event
        .get("session_id")
        .or_else(|| event.get("conversation_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let cwd = event.get("cwd").and_then(Value::as_str);
    let project = event.get("project").and_then(Value::as_str);
    let prompt = event
        .get("prompt_full")
        .or_else(|| event.get("prompt"))
        .and_then(Value::as_str);
    let mut files: Vec<String> = event
        .get("files")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if files.is_empty() {
        if let Some(path) = event
            .pointer("/tool_input/file_path")
            .or_else(|| event.pointer("/tool_input/path"))
            .and_then(Value::as_str)
        {
            files.push(path.to_owned());
        }
    }
    let agent = state.store.hook_event(
        &who.machine,
        &tool,
        session_id,
        name,
        cwd,
        project,
        prompt,
        &files,
    )?;
    let mut parts = Vec::new();
    if let Some(agent) = agent {
        parts.push(format!(
            "Доска Очага: {} — {} ({}).",
            agent.text,
            agent.status.as_deref().unwrap_or("active"),
            agent.machine
        ));
    }
    if !session_id.is_empty() {
        let key = format!("{tool}-{session_id}");
        if let Ok(notes) = state.store.notes_take(&key) {
            let text = ochag_store::Store::render_notes(&notes);
            if !text.is_empty() {
                parts.push(text);
            }
        }
    }
    Ok(Json(json!({"context": parts.join("\n\n")})))
}

pub async fn snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    state.store.touch_machine(&who.machine, None)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn board_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let agents = state.store.board_list()?;
    let machines: std::collections::BTreeSet<String> =
        agents.iter().map(|agent| agent.machine.clone()).collect();
    let count = agents.len();
    Ok(Json(json!({
        "agents": agents,
        "count": count,
        "machines": machines.into_iter().collect::<Vec<_>>(),
    })))
}

pub async fn board_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let task = object
        .get("task")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("нужно строковое поле task".into()))?;
    let tool = object.get("tool").and_then(Value::as_str).unwrap_or("mcp");
    let session_id = object
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&who.machine);
    let project = object
        .get("project")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty());
    let cwd = object
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty());
    let agent = state
        .store
        .board_task(&who.machine, tool, session_id, task, project, cwd)?;
    Ok(Json(serde_json::to_value(agent).unwrap_or(Value::Null)))
}

fn board_api_key(who: &Identity, body: Option<&Value>) -> String {
    if let Some(key) = body
        .and_then(|value| value.get("from_key"))
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
    {
        return key.trim().to_owned();
    }
    format!("mcp-{}", who.machine)
}

pub async fn board_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let target = object
        .get("target")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле target".into()))?;
    let text = object
        .get("text")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле text".into()))?;
    let from_key = board_api_key(&who, Some(&body));
    let label = format!("{} (api)", who.machine);
    let outcome = state
        .store
        .note_send(target, text, Some(&from_key), &label)?;
    Ok(Json(serde_json::to_value(outcome).unwrap_or(Value::Null)))
}

pub async fn board_reply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле text".into()))?;
    let key = board_api_key(&who, Some(&body));
    let label = format!("{} (api)", who.machine);
    let outcome = state.store.note_reply(&key, &label, text)?;
    Ok(Json(serde_json::to_value(outcome).unwrap_or(Value::Null)))
}

pub async fn notes_take(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let key = body
        .get("key")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned())
        .unwrap_or_else(|| format!("mcp-{}", who.machine));
    let notes = state.store.notes_take(&key)?;
    let text = ochag_store::Store::render_notes(&notes);
    let count = notes.len();
    Ok(Json(
        json!({"notes": notes, "text": text, "count": count, "key": key}),
    ))
}

pub async fn notes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let notes = state.store.notes_list(limit)?;
    let count = notes.len();
    Ok(Json(json!({"notes": notes, "count": count})))
}

pub async fn apps_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let machine = query
        .get("machine")
        .map(String::as_str)
        .filter(|value| !value.is_empty());
    let project = query
        .get("project")
        .map(String::as_str)
        .filter(|value| !value.is_empty());
    if machine.map(str::len).unwrap_or(0) > 120 || project.map(str::len).unwrap_or(0) > 120 {
        return Err(ApiError::BadRequest("фильтр слишком длинный".into()));
    }
    let listing = state.store.apps_list(machine, project)?;
    Ok(Json(listing))
}

pub async fn apps_publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let result = state.store.apps_publish(&who.machine, &body)?;
    Ok(Json(result))
}

pub async fn app_icon(
    State(state): State<AppState>,
    Path((machine, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let icon = state
        .store
        .apps_icon(&machine, &id)?
        .ok_or_else(|| ApiError::NotFound("иконка не найдена".into()))?;
    let etag = format!("\"{}\"", &ochag_store::bytes_hash(&icon)[..24]);
    if headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == etag)
    {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "image/png")
        .header(CACHE_CONTROL, "private, max-age=300")
        .header(ETAG, etag)
        .body(Body::from(icon))
        .map_err(|_| ApiError::Internal("не удалось собрать ответ с иконкой".into()))
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, forgejo::ForgejoError> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::task::spawn_blocking(task).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(ApiError::Unavailable(error.message())),
        Err(_) => Err(ApiError::Internal("фоновая задача Forgejo упала".into())),
    }
}

pub async fn forgejo_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let project_map = project_map(&state);
    let account = config.username.clone();
    let url = config.url.clone();
    let (user, repos) = blocking(move || {
        let user = forgejo::user_blocking(&config)?;
        let mut repos = forgejo::repos_blocking(&config)?;
        for repo in &mut repos {
            let name = repo["name"].as_str().unwrap_or("").to_lowercase();
            if let Some(project) = project_map.get(&name) {
                repo["project"] = json!(project);
            }
        }
        Ok((user, repos))
    })
    .await?;
    let matched = repos
        .iter()
        .filter(|repo| repo.get("project").is_some())
        .count();
    let count = repos.len();
    Ok(Json(json!({
        "configured": true,
        "account": account,
        "url": url,
        "user": user,
        "repos": repos,
        "count": count,
        "matched_projects": matched,
    })))
}

fn project_map(state: &AppState) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if let Ok(projects) = state.store.projects() {
        for project in projects {
            if let Some(name) = project["project"].as_str() {
                map.insert(name.to_lowercase(), name.to_owned());
            }
        }
    }
    map
}

pub async fn forgejo_repo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let full = format!("{owner}/{repo}");
    let mut overview = blocking(move || forgejo::repo_overview_blocking(&config, &full)).await?;
    let projects = project_map(&state);
    if let Some(project) = projects.get(&repo.to_lowercase()) {
        overview["project"] = json!(project);
    }
    Ok(Json(overview))
}

pub async fn forgejo_issues(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let repo = query
        .get("repo")
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let state_name = query
        .get("state")
        .map(String::as_str)
        .unwrap_or("open")
        .to_owned();
    let kind = query
        .get("kind")
        .map(String::as_str)
        .unwrap_or("issues")
        .to_owned();
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 100);
    let kind_for_task = kind.clone();
    let state_for_task = state_name.clone();
    let items = blocking(move || {
        forgejo::issues_blocking(
            &config,
            repo.as_deref(),
            &state_for_task,
            &kind_for_task,
            limit,
        )
    })
    .await?;
    let count = items.len();
    Ok(Json(json!({
        "items": items,
        "count": count,
        "state": state_name,
        "kind": kind,
    })))
}

pub async fn forgejo_create_issue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let repo = body
        .get("repo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let text = body
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let issue =
        blocking(move || forgejo::create_issue_blocking(&config, &repo, &title, &text)).await?;
    Ok(Json(issue))
}

pub async fn forgejo_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let repo = body
        .get("repo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let number = body
        .get("number")
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::BadRequest("нужно целое поле number".into()))?;
    let text = body
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let comment =
        blocking(move || forgejo::comment_issue_blocking(&config, &repo, number, &text)).await?;
    Ok(Json(comment))
}

pub async fn forgejo_actions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let repo = query
        .get("repo")
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 50);
    let items =
        blocking(move || forgejo::actions_blocking(&config, repo.as_deref(), limit)).await?;
    let count = items.len();
    Ok(Json(json!({"items": items, "count": count})))
}

pub async fn forgejo_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 50);
    let items = blocking(move || forgejo::notifications_blocking(&config, limit)).await?;
    let count = items.len();
    Ok(Json(json!({"items": items, "count": count})))
}

fn forgejo_fields(body: &Value, strings: &[&str], booleans: &[&str]) -> Result<Value, ApiError> {
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let mut out = serde_json::Map::new();
    for key in strings {
        if let Some(value) = object.get(*key).filter(|value| !value.is_null()) {
            let text = value
                .as_str()
                .ok_or_else(|| ApiError::BadRequest(format!("поле {key}: ожидается строка")))?;
            out.insert((*key).to_owned(), json!(text));
        }
    }
    for key in booleans {
        if let Some(value) = object.get(*key).filter(|value| !value.is_null()) {
            let flag = value.as_bool().ok_or_else(|| {
                ApiError::BadRequest(format!("поле {key}: ожидается true или false"))
            })?;
            out.insert((*key).to_owned(), json!(flag));
        }
    }
    Ok(Value::Object(out))
}

fn log_rest(state: &AppState, who: &Identity, kind: &str, title: &str) {
    let _ = state.store.log_system_event(
        kind,
        None,
        Some(&who.machine),
        &who.machine,
        Some("forgejo"),
        title,
    );
}

pub async fn forgejo_orgs(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let orgs = blocking(move || forgejo::user_orgs_blocking(&config)).await?;
    let count = orgs.len();
    Ok(Json(json!({"orgs": orgs, "count": count})))
}

pub async fn forgejo_org(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let org_for_task = org.clone();
    let info = blocking(move || forgejo::org_get_blocking(&config, &org_for_task)).await?;
    let config = forgejo_config(&state)?;
    let org_for_task = org.clone();
    let members = blocking(move || forgejo::org_members_blocking(&config, &org_for_task)).await?;
    let config = forgejo_config(&state)?;
    let org_for_task = org.clone();
    let teams = blocking(move || forgejo::org_teams_blocking(&config, &org_for_task)).await?;
    let config = forgejo_config(&state)?;
    let org_for_task = org.clone();
    let repos = blocking(move || forgejo::org_repos_blocking(&config, &org_for_task)).await?;
    Ok(Json(json!({
        "org": info,
        "members": members,
        "teams": teams,
        "repos": repos,
    })))
}

pub async fn forgejo_org_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let username = object
        .get("username")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле username".into()))?
        .to_owned();
    let payload = forgejo_fields(
        &body,
        &[
            "full_name",
            "description",
            "website",
            "location",
            "visibility",
        ],
        &[],
    )?;
    let config = forgejo_config(&state)?;
    let username_task = username.clone();
    let org =
        blocking(move || forgejo::org_create_blocking(&config, &username_task, &payload)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.org.created",
        &format!("Создана организация {username}"),
    );
    Ok(Json(org))
}

pub async fn forgejo_org_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let payload = forgejo_fields(
        &body,
        &[
            "full_name",
            "description",
            "website",
            "location",
            "email",
            "visibility",
        ],
        &["repo_admin_change_team_access"],
    )?;
    let config = forgejo_config(&state)?;
    let org_task = org.clone();
    let edited = blocking(move || forgejo::org_edit_blocking(&config, &org_task, &payload)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.org.edited",
        &format!("Изменена организация {org}"),
    );
    Ok(Json(edited))
}

pub async fn forgejo_org_rename(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let new_name = body
        .get("new_name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле new_name".into()))?
        .to_owned();
    let config = forgejo_config(&state)?;
    let (org_task, new_task) = (org.clone(), new_name.clone());
    let result =
        blocking(move || forgejo::org_rename_blocking(&config, &org_task, &new_task)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.org.renamed",
        &format!("{org} → {new_name}"),
    );
    Ok(Json(result))
}

pub async fn forgejo_org_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let org_task = org.clone();
    let result = blocking(move || forgejo::org_delete_blocking(&config, &org_task)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.org.deleted",
        &format!("Удалена организация {org}"),
    );
    Ok(Json(result))
}

pub async fn forgejo_org_member_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, username)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let (org_task, user_task) = (org.clone(), username.clone());
    let result =
        blocking(move || forgejo::org_member_remove_blocking(&config, &org_task, &user_task))
            .await?;
    Ok(Json(result))
}

pub async fn forgejo_team_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле name".into()))?
        .to_owned();
    let mut payload = forgejo_fields(
        &body,
        &["description", "permission"],
        &["can_create_org_repo", "includes_all_repositories"],
    )?;
    payload["name"] = json!(name);
    let config = forgejo_config(&state)?;
    let org_task = org.clone();
    let team =
        blocking(move || forgejo::team_create_blocking(&config, &org_task, &payload)).await?;
    Ok(Json(team))
}

pub async fn forgejo_team_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let result = blocking(move || forgejo::team_delete_blocking(&config, id)).await?;
    Ok(Json(result))
}

pub async fn forgejo_team_member_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, username)): Path<(i64, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let user_task = username.clone();
    let result =
        blocking(move || forgejo::team_member_add_blocking(&config, id, &user_task)).await?;
    Ok(Json(result))
}

pub async fn forgejo_team_member_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, username)): Path<(i64, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let user_task = username.clone();
    let result =
        blocking(move || forgejo::team_member_remove_blocking(&config, id, &user_task)).await?;
    Ok(Json(result))
}

pub async fn forgejo_repo_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле name".into()))?
        .to_owned();
    let owner = object
        .get("owner")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let fields = forgejo_fields(
        &body,
        &["description", "default_branch"],
        &["private", "auto_init"],
    )?;
    let mut payload = fields.as_object().cloned().unwrap_or_default();
    payload.insert("name".into(), json!(name));
    payload
        .entry("private".to_owned())
        .or_insert_with(|| json!(true));
    payload
        .entry("auto_init".to_owned())
        .or_insert_with(|| json!(true));
    payload
        .entry("default_branch".to_owned())
        .or_insert_with(|| json!("main"));
    let config = forgejo_config(&state)?;
    let created = blocking(move || {
        forgejo::repo_create_blocking(&config, owner.as_deref(), &Value::Object(payload))
    })
    .await?;
    log_rest(
        &state,
        &who,
        "forgejo.repo.created",
        &format!("Создан репозиторий {name}"),
    );
    Ok(Json(created))
}

pub async fn forgejo_repo_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let payload = forgejo_fields(
        &body,
        &["name", "description", "default_branch"],
        &[
            "private",
            "archived",
            "has_issues",
            "has_pull_requests",
            "has_wiki",
            "has_actions",
        ],
    )?;
    if payload.as_object().is_some_and(|map| map.is_empty()) {
        return Err(ApiError::BadRequest(
            "нужно хотя бы одно изменяемое поле".into(),
        ));
    }
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let full_task = full.clone();
    let edited =
        blocking(move || forgejo::repo_edit_blocking(&config, &full_task, &payload)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.repo.edited",
        &format!("Изменён репозиторий {full}"),
    );
    Ok(Json(edited))
}

pub async fn forgejo_repo_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let full_task = full.clone();
    let result = blocking(move || forgejo::repo_delete_blocking(&config, &full_task)).await?;
    log_rest(
        &state,
        &who,
        "forgejo.repo.deleted",
        &format!("Удалён репозиторий {full}"),
    );
    Ok(Json(result))
}

pub async fn forgejo_repo_transfer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let new_owner = body
        .get("new_owner")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле new_owner".into()))?
        .to_owned();
    let team_ids: Option<Vec<i64>> = match body.get("team_ids") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                let id = item
                    .as_i64()
                    .ok_or_else(|| ApiError::BadRequest("team_ids: нужны целые id".into()))?;
                out.push(id);
            }
            Some(out)
        }
        Some(_) => return Err(ApiError::BadRequest("team_ids: ожидается массив".into())),
    };
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let (full_task, owner_task) = (full.clone(), new_owner.clone());
    let result = blocking(move || {
        forgejo::repo_transfer_blocking(&config, &full_task, &owner_task, team_ids.as_ref())
    })
    .await?;
    log_rest(
        &state,
        &who,
        "forgejo.repo.transferred",
        &format!("{full} → {new_owner}"),
    );
    Ok(Json(result))
}

pub async fn forgejo_repo_fork(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let organization = body
        .get("organization")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let full_task = full.clone();
    let fork = blocking(move || {
        forgejo::repo_fork_blocking(
            &config,
            &full_task,
            organization.as_deref(),
            name.as_deref(),
        )
    })
    .await?;
    Ok(Json(fork))
}

pub async fn forgejo_branch_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("нужно поле name".into()))?
        .to_owned();
    let from = body.get("from").and_then(Value::as_str).map(str::to_owned);
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let full_task = full.clone();
    let created = blocking(move || {
        forgejo::branch_create_blocking(&config, &full_task, &name, from.as_deref())
    })
    .await?;
    Ok(Json(created))
}

pub async fn forgejo_branch_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo, branch)): Path<(String, String, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let deleted =
        blocking(move || forgejo::branch_delete_blocking(&config, &full, &branch)).await?;
    Ok(Json(deleted))
}

pub async fn forgejo_collaborator_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo, username)): Path<(String, String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let permission = body
        .get("permission")
        .and_then(Value::as_str)
        .unwrap_or("write")
        .to_owned();
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let result = blocking(move || {
        forgejo::collaborator_add_blocking(&config, &full, &username, &permission)
    })
    .await?;
    Ok(Json(result))
}

pub async fn forgejo_collaborator_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo, username)): Path<(String, String, String)>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let full = format!("{owner}/{repo}");
    let config = forgejo_config(&state)?;
    let result =
        blocking(move || forgejo::collaborator_remove_blocking(&config, &full, &username)).await?;
    Ok(Json(result))
}

fn parse_category_str(value: &str) -> Result<Category, ApiError> {
    Category::ALL
        .iter()
        .copied()
        .find(|category| category.as_str() == value)
        .ok_or_else(|| ApiError::BadRequest(format!("неизвестная категория {value:?}")))
}

fn string_list_from_value(value: &Value, field: &str) -> Result<Vec<String>, ApiError> {
    let items = value
        .as_array()
        .ok_or_else(|| ApiError::BadRequest(format!("{field}: ожидается массив строк")))?;
    let mut out = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .ok_or_else(|| ApiError::BadRequest(format!("{field}: ожидается массив строк")))?;
        out.push(text.to_owned());
    }
    Ok(out)
}

pub async fn memory_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let current = state
        .store
        .get(&id, false)?
        .ok_or_else(|| ApiError::NotFound(format!("запись {id} не найдена")))?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let allowed = [
        "title",
        "what",
        "why",
        "impact",
        "details",
        "tags",
        "category",
        "project",
        "related_files",
        "covers",
    ];
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ApiError::BadRequest(format!("неизвестное поле {key:?}")));
        }
    }
    let covers = current
        .extra
        .get("covers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut input = MemoryInput {
        title: current.title.clone(),
        what: current.what.clone(),
        why: current.why.clone(),
        impact: current.impact.clone(),
        details: current.details.clone(),
        tags: current.tags.clone(),
        category: current
            .category
            .as_deref()
            .and_then(|name| parse_category_str(name).ok()),
        project: current.project.clone(),
        related_files: current.related_files.clone(),
        covers,
    };
    let text_field = |key: &str| -> Result<Option<String>, ApiError> {
        match object.get(key) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(String::new())),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(ApiError::BadRequest(format!(
                "поле {key}: ожидается строка"
            ))),
        }
    };
    if let Some(value) = text_field("title")? {
        input.title = value;
    }
    if let Some(value) = text_field("what")? {
        input.what = value;
    }
    if let Some(value) = text_field("why")? {
        input.why = if value.trim().is_empty() {
            None
        } else {
            Some(value)
        };
    }
    if let Some(value) = text_field("impact")? {
        input.impact = if value.trim().is_empty() {
            None
        } else {
            Some(value)
        };
    }
    if let Some(value) = text_field("details")? {
        input.details = if value.trim().is_empty() {
            None
        } else {
            Some(value)
        };
    }
    if let Some(value) = text_field("project")? {
        input.project = value;
    }
    if let Some(value) = text_field("category")? {
        input.category = Some(parse_category_str(&value)?);
    }
    if let Some(value) = object.get("tags") {
        input.tags = string_list_from_value(value, "tags")?;
    }
    if let Some(value) = object.get("related_files") {
        input.related_files = string_list_from_value(value, "related_files")?;
    }
    if let Some(value) = object.get("covers") {
        input.covers = string_list_from_value(value, "covers")?;
    }
    let actor = format!("{} (api)", who.machine);
    let updated = state.store.update_memory(&id, &input, &actor)?;
    Ok(Json(serde_json::to_value(updated).unwrap_or(Value::Null)))
}

pub async fn memory_archive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let reason = body
        .as_ref()
        .and_then(|Json(value)| value.get("reason").and_then(Value::as_str))
        .map(str::to_owned);
    let actor = format!("{} (api)", who.machine);
    let memory = state.store.archive_memory(&id, reason.as_deref(), &actor)?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

pub async fn memory_revert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let revision = body
        .get("revision")
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::BadRequest("нужно целое поле revision".into()))?;
    let actor = format!("{} (api)", who.machine);
    let memory = state.store.revert_memory(&id, revision, &actor)?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

fn valid_machine_name(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    value.chars().count() <= 60
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub async fn machines(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let machines = state.store.machines()?;
    let count = machines.len();
    Ok(Json(json!({"machines": machines, "count": count})))
}

pub async fn tokens_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let tokens = state.store.tokens()?;
    let count = tokens.len();
    Ok(Json(json!({"tokens": tokens, "count": count})))
}

pub async fn token_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let machine = body
        .get("machine")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !valid_machine_name(machine) {
        return Err(ApiError::BadRequest(
            "machine: латиница, цифры, точка, дефис или подчёркивание, до 60 знаков".into(),
        ));
    }
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("agent");
    if !matches!(scope, "agent" | "admin") {
        return Err(ApiError::BadRequest(
            "scope: допустимы agent или admin".into(),
        ));
    }
    let note = body.get("note").and_then(Value::as_str);
    let (id, token) = state.store.create_token(machine, scope, note)?;
    let _ = state.store.log_system_event(
        "token.created",
        None,
        Some(machine),
        &who.machine,
        Some(&id.to_string()),
        &format!("токен #{id} для {machine} ({scope})"),
    );
    Ok(Json(
        json!({"id": id, "machine": machine, "scope": scope, "note": note, "token": token}),
    ))
}

pub async fn token_revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let revoked = state.store.revoke_token(id)?;
    let _ = state.store.log_system_event(
        "token.revoked",
        None,
        None,
        &who.machine,
        Some(&id.to_string()),
        &format!("отзыв токена #{id}"),
    );
    Ok(Json(json!({"ok": true, "id": id, "revoked": revoked})))
}

pub async fn events_stream(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    require_identity(&state, &headers)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let since = query
        .get("since")
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(now);
    let stream = futures_util::stream::unfold((state, since), |(state, since)| async move {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let events = state
            .store
            .events(None, None, None, Some(since), None, 100)
            .unwrap_or_default();
        let mut latest = since;
        let mut payload = String::new();
        for event in events.iter().rev() {
            if let Some(at) = event["at"].as_f64() {
                latest = latest.max(at);
            }
            payload.push_str(&format!("id: {}\ndata: {}\n\n", event["id"], event));
        }
        if payload.is_empty() {
            payload.push_str(": ping\n\n");
        }
        let next = if latest > since {
            latest + 0.000001
        } else {
            since
        };
        Some((Ok::<_, std::convert::Infallible>(payload), (state, next)))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .map_err(|_| ApiError::Internal("не удалось открыть поток событий".into()))
}

pub async fn export_memories(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    Ok(Json(state.store.export_memories()?))
}

pub async fn import_memories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    if who.scope != "admin" {
        return Err(ApiError::Forbidden(
            "импорт памяти доступен только токену администратора".into(),
        ));
    }
    let added = state.store.import_memories(&body)?;
    Ok(Json(json!({"imported": added})))
}

fn forgejo_config(state: &AppState) -> Result<forgejo::ForgejoConfig, ApiError> {
    match forgejo::load(&state.data_dir) {
        Ok(Some(config)) => Ok(config),
        Ok(None) => Err(ApiError::Unavailable(
            "Forgejo пока не подключён в Очаге".into(),
        )),
        Err(error) => Err(ApiError::Unavailable(error.message())),
    }
}

pub async fn forgejo_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    if who.scope != "admin" {
        return Err(ApiError::Forbidden(
            "сохранение настроек Forgejo доступно только токену администратора".into(),
        ));
    }
    let config = forgejo::save(&state.data_dir, &body).map_err(|error| match error {
        forgejo::ForgejoError::InvalidConfiguration => ApiError::BadRequest(
            "некорректные настройки Forgejo: нужны https-адрес, username и токен или пароль".into(),
        ),
        other => ApiError::Internal(other.message()),
    })?;
    let _ = state.store.log_system_event(
        "forgejo.configured",
        None,
        None,
        &who.machine,
        None,
        "настройки Forgejo сохранены",
    );
    Ok(Json(forgejo::public_settings(Some(&config))))
}

pub async fn forgejo_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_identity(&state, &headers)?;
    let settings = match forgejo::load(&state.data_dir) {
        Ok(config) => forgejo::public_settings(config.as_ref()),
        Err(error) => return Err(ApiError::Unavailable(error.message())),
    };
    let response = Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/json")
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from(settings.to_string()))
        .map_err(|_| ApiError::Internal("не удалось собрать ответ Forgejo".into()))?;
    Ok(response)
}

pub async fn forgejo_credentials(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let payload = forgejo::credentials_json(&config);
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/json")
        .header(CACHE_CONTROL, "no-store")
        .header("pragma", "no-cache")
        .body(Body::from(payload.to_string()))
        .map_err(|_| ApiError::Internal("не удалось собрать ответ Forgejo".into()))
}

pub async fn forgejo_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let config = forgejo_config(&state)?;
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("нужно строковое поле path".into()))?;
    let method = body.get("method").and_then(Value::as_str).unwrap_or("GET");
    let data = body.get("data").filter(|value| !value.is_null());
    let value = forgejo::api_call(&config, method, path, data)
        .await
        .map_err(|error| ApiError::Unavailable(error.message()))?;
    Ok(Json(value))
}

pub async fn events_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let kinds: Vec<String> = query
        .get("kinds")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let number =
        |key: &str| -> Option<f64> { query.get(key).and_then(|value| value.parse::<f64>().ok()) };
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(150)
        .clamp(1, 500);
    let events = state.store.events(
        query.get("project").map(String::as_str),
        query.get("machine").map(String::as_str),
        if kinds.is_empty() { None } else { Some(&kinds) },
        number("since"),
        number("before"),
        limit,
    )?;
    let count = events.len();
    Ok(Json(json!({"events": events, "count": count})))
}

pub async fn archive_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let project = query
        .get("project")
        .map(String::as_str)
        .filter(|value| !value.is_empty());
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 200);
    let overview = state.store.archive_overview(project, limit)?;
    Ok(Json(overview))
}

pub async fn attention(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 100);
    let attention = state.store.attention(
        query
            .get("project")
            .map(String::as_str)
            .filter(|v| !v.is_empty()),
        limit,
    )?;
    Ok(Json(attention))
}

pub async fn memory_similar(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let threshold = query
        .get("threshold")
        .and_then(|value| value.parse::<f32>().ok())
        .unwrap_or(0.9)
        .clamp(0.5, 1.0);
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 50);
    let items = state.store.similar_memories(&id, threshold, limit)?;
    let count = items.len();
    Ok(Json(
        json!({"items": items, "count": count, "threshold": threshold}),
    ))
}

pub async fn memory_merge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let keep = body.get("keep").and_then(Value::as_str).unwrap_or("");
    let drop_id = body.get("drop").and_then(Value::as_str).unwrap_or("");
    let reason = body.get("reason").and_then(Value::as_str);
    if keep.is_empty() || drop_id.is_empty() {
        return Err(ApiError::BadRequest("нужны поля keep и drop".into()));
    }
    let actor = format!("{} (api)", who.machine);
    let memory = state.store.merge_memories(keep, drop_id, &actor, reason)?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

pub async fn memory_not_duplicate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let a = body.get("a").and_then(Value::as_str).unwrap_or("").trim();
    let b = body.get("b").and_then(Value::as_str).unwrap_or("").trim();
    if a.is_empty() || b.is_empty() || a == b {
        return Err(ApiError::BadRequest("нужны разные id a и b".into()));
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    state.store.dismiss_duplicate(a, b)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn memory_reviewed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() {
        return Err(ApiError::BadRequest("нужно поле id".into()));
    }
    let note = body.get("note").and_then(Value::as_str);
    let actor = format!("{} (api)", who.machine);
    let memory = state.store.mark_reviewed(id, &actor, note)?;
    Ok(Json(serde_json::to_value(memory).unwrap_or(Value::Null)))
}

pub async fn project_rename(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let to = body
        .get("to")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("нужно поле to".into()))?;
    let actor = format!("{} (api)", who.machine);
    let moved = state.store.rename_project(&name, to, &actor)?;
    Ok(Json(json!({"moved": moved, "project": to})))
}

pub async fn project_archive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let note =
        body.and_then(|Json(value)| value.get("note").and_then(Value::as_str).map(str::to_owned));
    let actor = format!("{} (api)", who.machine);
    state
        .store
        .archive_project(&name, true, &actor, note.as_deref())?;
    Ok(Json(json!({"project": name, "status": "archived"})))
}

pub async fn project_restore(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let actor = format!("{} (api)", who.machine);
    state.store.archive_project(&name, false, &actor, None)?;
    Ok(Json(json!({"project": name, "status": "active"})))
}

pub async fn eras(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let list = state.store.eras(
        query
            .get("project")
            .map(String::as_str)
            .filter(|v| !v.is_empty()),
    )?;
    Ok(Json(json!({"eras": list, "count": list.len()})))
}

pub async fn era_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let project = body.get("project").and_then(Value::as_str).unwrap_or("");
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let starts = body.get("starts").and_then(Value::as_str).unwrap_or("");
    let note = body.get("note").and_then(Value::as_str);
    let id = body.get("id").and_then(Value::as_i64);
    let saved = state.store.save_era(project, name, starts, note, id)?;
    Ok(Json(json!({"ok": true, "id": saved})))
}

pub async fn era_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let deleted = state.store.delete_era(id)?;
    Ok(Json(json!({"ok": true, "deleted": deleted})))
}

pub async fn project_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let mut summary = state.store.project_summary(&name)?;
    if let Ok(Some(config)) = forgejo::load(&state.data_dir) {
        let project = name.clone();
        if let Ok(Ok(Some(repo))) = tokio::task::spawn_blocking(move || {
            forgejo::repo_for_project_blocking(&config, &project)
        })
        .await
        {
            summary["forgejo"] = repo;
        }
    }
    Ok(Json(summary))
}

pub async fn project_cover(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let items = state.store.project_cover(&name)?;
    let count = items.len();
    Ok(Json(
        json!({"project": name, "items": items, "count": count}),
    ))
}

pub async fn rules_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let overview = state.store.rules_overview()?;
    Ok(Json(serde_json::to_value(overview).unwrap_or(Value::Null)))
}

pub async fn rules_build(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let host = query.get("host").map(String::as_str).unwrap_or("").trim();
    let agent = query
        .get("agent")
        .map(String::as_str)
        .unwrap_or("codex")
        .trim();
    if host.is_empty() {
        return Err(ApiError::BadRequest("нужен параметр host".into()));
    }
    let built = state.store.rules_build(host, agent)?;
    Ok(Json(serde_json::to_value(built).unwrap_or(Value::Null)))
}

pub async fn rules_part(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_identity(&state, &headers)?;
    let part = state
        .store
        .rule_part(&name)?
        .ok_or_else(|| ApiError::NotFound(format!("часть правил {name} не найдена")))?;
    Ok(Json(serde_json::to_value(part).unwrap_or(Value::Null)))
}

pub async fn rules_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("ожидается JSON-объект".into()))?;
    let text = object
        .get("body")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("нужно строковое поле body".into()))?;
    let note = object.get("note").and_then(Value::as_str);
    let actor = format!("{} (api)", who.machine);
    let changed = state.store.rule_save(&name, text, &actor, note)?;
    Ok(Json(json!({"name": name, "changed": changed})))
}

pub async fn rules_revert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let who = require_identity(&state, &headers)?;
    let revision = body
        .get("revision")
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::BadRequest("нужно целое поле revision".into()))?;
    let actor = format!("{} (api)", who.machine);
    let changed = state.store.rule_revert(&name, revision, &actor)?;
    Ok(Json(
        json!({"name": name, "revision": revision, "changed": changed}),
    ))
}

pub async fn not_found() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"ok": false, "code": "not_found", "error": "маршрут не найден"})),
    )
}

// Keep the response type mention for callers that use the re-exported outcome.
#[allow(dead_code)]
fn _outcome_type_check(_outcome: SaveOutcome) {}
