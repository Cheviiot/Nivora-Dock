//! Forgejo access of the owner, shared with authenticated machines.
//!
//! Configuration lives in `<data>/forgejo.json` (0600) and is separate from the
//! memory database. The password is returned only by the bearer-authenticated
//! credentials endpoint and is never exposed to unauthenticated web callers.

use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct ForgejoConfig {
    pub url: String,
    /// Optional transport URL for API calls inside the Umbrel Docker network
    /// (e.g. `http://forgejo_server_1:3000`). Response links still use `url`.
    pub api_url: Option<String>,
    pub username: String,
    pub password: String,
    pub user_name: String,
    pub user_email: String,
}

#[derive(Debug)]
pub enum ForgejoError {
    InvalidConfiguration,
    Missing,
    Http(String),
    HttpStatus(u16, String),
}

impl ForgejoError {
    pub fn message(&self) -> String {
        match self {
            ForgejoError::InvalidConfiguration => "Некорректные настройки Forgejo в Очаге".into(),
            ForgejoError::Missing => "Forgejo пока не подключён в Очаге".into(),
            ForgejoError::Http(message) => message.clone(),
            ForgejoError::HttpStatus(code, detail) if detail.is_empty() => {
                format!("Forgejo API ответил кодом {code}")
            }
            ForgejoError::HttpStatus(code, detail) => {
                format!("Forgejo API ответил кодом {code}: {detail}")
            }
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, ForgejoError::HttpStatus(404, _))
    }
}

fn status_error(status: reqwest::StatusCode, text: &str) -> ForgejoError {
    let detail = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| text.trim().chars().take(240).collect());
    ForgejoError::HttpStatus(status.as_u16(), detail)
}

fn valid_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || rest.contains('@') || rest.contains('?') || rest.contains('#') {
        return false;
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    if authority.is_empty() || path.is_some_and(|path| !path.is_empty()) {
        return false;
    }
    if authority.starts_with(':') || authority.ends_with(':') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return false;
    }
    if let Some((_, port)) = authority.split_once(':') {
        return !port.is_empty() && port.chars().all(|c| c.is_ascii_digit());
    }
    true
}

fn field(
    data: &serde_json::Map<String, Value>,
    key: &str,
    required: bool,
) -> Result<String, ForgejoError> {
    let value = data.get(key).and_then(Value::as_str).unwrap_or("");
    if value.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
        return Err(ForgejoError::InvalidConfiguration);
    }
    if required && value.trim().is_empty() {
        return Err(ForgejoError::InvalidConfiguration);
    }
    Ok(value.to_owned())
}

fn valid_api_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("http://") else {
        return false;
    };
    if rest.is_empty()
        || rest.contains('@')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('/')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            (host, Some(port))
        }
        Some(_) => return false,
        None => (rest, None),
    };
    if host.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let octets = ip.octets();
        let tailscale = octets[0] == 100 && (64..=127).contains(&octets[1]);
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || tailscale;
    }
    if host == "localhost" {
        return true;
    }
    // Single-label Docker service names on the Umbrel network (forgejo_server_1).
    let _ = port;
    !host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

/// Transport URL for Forgejo API calls. On Umbrel the Forgejo container is
/// reachable as `forgejo_server_1:3000` on the shared network; `api_url` in
/// `forgejo.json` overrides it, otherwise the public URL is used.
pub fn api_base(config: &ForgejoConfig) -> String {
    if let Some(api_url) = &config.api_url {
        return api_url.clone();
    }
    if std::net::ToSocketAddrs::to_socket_addrs(&("forgejo_server_1", 3000))
        .map(|mut addrs| addrs.next().is_some())
        .unwrap_or(false)
    {
        return "http://forgejo_server_1:3000".to_owned();
    }
    config.url.clone()
}

fn parse_config(value: &Value) -> Result<ForgejoConfig, ForgejoError> {
    let data = value
        .as_object()
        .ok_or(ForgejoError::InvalidConfiguration)?;
    let url = field(data, "url", true)?;
    if !valid_url(&url) {
        return Err(ForgejoError::InvalidConfiguration);
    }
    let username = field(data, "username", true)?;
    let password = field(data, "password", true)?;
    let user_name = field(data, "user_name", false)?;
    let user_email = field(data, "user_email", false)?;
    let api_url = field(data, "api_url", false)?;
    let api_url = if api_url.is_empty() {
        None
    } else if valid_api_url(&api_url) {
        Some(api_url.trim_end_matches('/').to_owned())
    } else {
        return Err(ForgejoError::InvalidConfiguration);
    };
    Ok(ForgejoConfig {
        url: url.trim_end_matches('/').to_owned(),
        api_url,
        username,
        password,
        user_name: if user_name.is_empty() {
            data.get("username")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        } else {
            user_name
        },
        user_email,
    })
}

pub fn load(data_dir: &Path) -> Result<Option<ForgejoConfig>, ForgejoError> {
    let path = data_dir.join("forgejo.json");
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ForgejoError::InvalidConfiguration),
    };
    let value: Value =
        serde_json::from_str(&raw).map_err(|_| ForgejoError::InvalidConfiguration)?;
    Ok(Some(parse_config(&value)?))
}

/// Atomically save Forgejo settings into `<data>/forgejo.json` with mode 0600.
pub fn save(data_dir: &Path, value: &Value) -> Result<ForgejoConfig, ForgejoError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let config = parse_config(value)?;
    let mut payload = serde_json::Map::new();
    payload.insert("url".into(), json!(config.url));
    if let Some(api_url) = &config.api_url {
        payload.insert("api_url".into(), json!(api_url));
    }
    payload.insert("username".into(), json!(config.username));
    payload.insert("password".into(), json!(config.password));
    payload.insert("user_name".into(), json!(config.user_name));
    payload.insert("user_email".into(), json!(config.user_email));
    let text = serde_json::to_string_pretty(&Value::Object(payload))
        .map_err(|_| ForgejoError::InvalidConfiguration)?;
    std::fs::create_dir_all(data_dir).map_err(|error| {
        ForgejoError::Http(format!("не удалось создать каталог данных: {error}"))
    })?;
    let tmp = data_dir.join(".forgejo.json.tmp");
    let path = data_dir.join("forgejo.json");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(&tmp).map_err(|error| {
        ForgejoError::Http(format!("не удалось записать настройки Forgejo: {error}"))
    })?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|error| {
            ForgejoError::Http(format!("не удалось записать настройки Forgejo: {error}"))
        })?;
    std::fs::rename(&tmp, &path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        ForgejoError::Http(format!("не удалось сохранить настройки Forgejo: {error}"))
    })?;
    Ok(config)
}

pub fn public_settings(config: Option<&ForgejoConfig>) -> Value {
    match config {
        None => json!({"configured": false}),
        Some(config) => json!({
            "configured": true,
            "url": config.url,
            "username": config.username,
            "user_name": config.user_name,
            "user_email": config.user_email,
        }),
    }
}

pub fn credentials_json(config: &ForgejoConfig) -> Value {
    json!({
        "url": config.url,
        "username": config.username,
        "password": config.password,
        "user_name": config.user_name,
        "user_email": config.user_email,
    })
}

pub fn host_of(url: &str) -> &str {
    url.strip_prefix("https://")
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
}

fn checked_request(method: &str, path: &str) -> Result<(reqwest::Method, String), ForgejoError> {
    let method = reqwest::Method::from_bytes(method.to_ascii_uppercase().as_bytes())
        .map_err(|_| ForgejoError::Http("неподдерживаемый метод Forgejo API".into()))?;
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(ForgejoError::Http(
            "неподдерживаемый метод Forgejo API".into(),
        ));
    }
    let path = path.trim_start_matches('/');
    if path.is_empty()
        || path.chars().any(|c| (c as u32) < 32)
        || path.contains("://")
        || path.starts_with("//")
        || path.contains('#')
        || path.split(['/', '?']).any(|part| part == "..")
    {
        return Err(ForgejoError::Http(
            "путь Forgejo API должен быть относительным".into(),
        ));
    }
    Ok((method, path.to_owned()))
}

/// Synchronous variant used by the sync MCP tool dispatcher.
pub fn api_call_blocking(
    config: &ForgejoConfig,
    method: &str,
    path: &str,
    data: Option<&Value>,
) -> Result<Value, ForgejoError> {
    // reqwest::blocking owns an internal runtime and panics if dropped inside
    // another Tokio runtime (the Axum MCP handler). Run it on a plain OS thread.
    let config = config.clone();
    let method = method.to_owned();
    let path = path.to_owned();
    let data = data.cloned();
    std::thread::spawn(move || api_call_blocking_inner(&config, &method, &path, data.as_ref()))
        .join()
        .map_err(|_| ForgejoError::Http("поток запроса к Forgejo упал".into()))?
}

fn api_call_blocking_inner(
    config: &ForgejoConfig,
    method: &str,
    path: &str,
    data: Option<&Value>,
) -> Result<Value, ForgejoError> {
    let (method, path) = checked_request(method, path)?;
    let url = format!("{}/api/v1/{path}", api_base(config));
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| ForgejoError::Http(format!("клиент Forgejo: {error}")))?;
    let mut request = client
        .request(method, &url)
        .basic_auth(&config.username, Some(&config.password))
        .header("Accept", "application/json");
    if let Some(data) = data {
        request = request.json(data);
    }
    let response = request
        .send()
        .map_err(|error| ForgejoError::Http(format!("Forgejo API недоступен: {error}")))?;
    let status = response.status();
    if status.is_redirection() {
        return Err(ForgejoError::Http(
            "Forgejo API перенаправил запрос на другой узел".into(),
        ));
    }
    let text = response
        .text()
        .map_err(|_| ForgejoError::Http("ответ Forgejo API не прочитан".into()))?;
    if !status.is_success() {
        return Err(status_error(status, &text));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// Call the fixed Forgejo API host. `path` is relative to `/api/v1/`; redirects are refused.
pub async fn api_call(
    config: &ForgejoConfig,
    method: &str,
    path: &str,
    data: Option<&Value>,
) -> Result<Value, ForgejoError> {
    let method = method.to_ascii_uppercase();
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(ForgejoError::Http(
            "неподдерживаемый метод Forgejo API".into(),
        ));
    }
    let path = path.trim_start_matches('/');
    if path.chars().any(|c| (c as u32) < 32) || path.is_empty() {
        return Err(ForgejoError::Http(
            "путь Forgejo API должен быть относительным".into(),
        ));
    }
    if path.contains("://")
        || path.starts_with("//")
        || path.contains('#')
        || path.split(['/', '?']).any(|part| part == "..")
    {
        return Err(ForgejoError::Http(
            "путь Forgejo API должен быть относительным".into(),
        ));
    }
    let url = format!("{}/api/v1/{path}", api_base(config));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| ForgejoError::Http(format!("клиент Forgejo: {error}")))?;
    let mut request = client
        .request(
            reqwest::Method::from_bytes(method.as_bytes())
                .map_err(|_| ForgejoError::Http("неподдерживаемый метод Forgejo API".into()))?,
            &url,
        )
        .basic_auth(&config.username, Some(&config.password))
        .header("Accept", "application/json");
    if let Some(data) = data {
        request = request.json(data);
    }
    let response = request
        .send()
        .await
        .map_err(|error| ForgejoError::Http(format!("Forgejo API недоступен: {error}")))?;
    let status = response.status();
    if status.is_redirection() {
        return Err(ForgejoError::Http(
            "Forgejo API перенаправил запрос на другой узел".into(),
        ));
    }
    let text = response
        .text()
        .await
        .map_err(|_| ForgejoError::Http("ответ Forgejo API не прочитан".into()))?;
    if !status.is_success() {
        return Err(status_error(status, &text));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn repo_parts(full: &str) -> Result<(String, String), ForgejoError> {
    let (owner, name) = full
        .trim()
        .split_once('/')
        .ok_or_else(|| ForgejoError::Http("репозиторий: ожидается owner/repo".into()))?;
    if !valid_segment(owner) || !valid_segment(name) {
        return Err(ForgejoError::Http(
            "репозиторий: owner и repo — латиница, цифры, точка, дефис, подчёркивание".into(),
        ));
    }
    Ok((owner.to_owned(), name.to_owned()))
}

fn first_line(value: &str, limit: usize) -> String {
    value
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(limit)
        .collect()
}

pub fn compact_repo(v: &Value) -> Value {
    json!({
        "id": v.get("id"),
        "name": v.get("name"),
        "full_name": v.get("full_name"),
        "owner": v.pointer("/owner/login"),
        "description": v.get("description").and_then(Value::as_str).unwrap_or(""),
        "private": v.get("private").and_then(Value::as_bool).unwrap_or(false),
        "fork": v.get("fork").and_then(Value::as_bool).unwrap_or(false),
        "archived": v.get("archived").and_then(Value::as_bool).unwrap_or(false),
        "empty": v.get("empty").and_then(Value::as_bool).unwrap_or(false),
        "default_branch": v.get("default_branch").and_then(Value::as_str).unwrap_or(""),
        "html_url": v.get("html_url"),
        "clone_url": v.get("clone_url"),
        "ssh_url": v.get("ssh_url"),
        "open_issues_count": v.get("open_issues_count").and_then(Value::as_i64).unwrap_or(0),
        "open_pr_counter": v.get("open_pr_counter").and_then(Value::as_i64).unwrap_or(0),
        "stars_count": v.get("stars_count").and_then(Value::as_i64).unwrap_or(0),
        "forks_count": v.get("forks_count").and_then(Value::as_i64).unwrap_or(0),
        "updated_at": v.get("updated_at"),
        "pushed_at": v.get("pushed_at"),
    })
}

pub fn compact_issue(v: &Value) -> Value {
    let labels: Vec<String> = v
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|label| label.get("name").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let is_pull = v
        .get("pull_request")
        .map(|pull| pull.is_object())
        .unwrap_or(false)
        || v.get("is_pull").and_then(Value::as_bool).unwrap_or(false);
    json!({
        "number": v.get("number"),
        "title": v.get("title"),
        "state": v.get("state"),
        "is_pull": is_pull,
        "html_url": v.get("html_url"),
        "comments": v.get("comments").and_then(Value::as_i64).unwrap_or(0),
        "user": v.pointer("/user/login"),
        "labels": labels,
        "repository": v.get("repository").and_then(|r| r.get("full_name")).and_then(Value::as_str),
        "created_at": v.get("created_at"),
        "updated_at": v.get("updated_at"),
    })
}

pub fn compact_commit(v: &Value) -> Value {
    let full_sha = v.get("sha").and_then(Value::as_str).unwrap_or("");
    let message = v
        .pointer("/commit/message")
        .and_then(Value::as_str)
        .unwrap_or("");
    json!({
        "sha": full_sha.chars().take(10).collect::<String>(),
        "full_sha": full_sha,
        "message": first_line(message, 200),
        "author": v.pointer("/commit/author/name").or_else(|| v.pointer("/author/login")),
        "date": v.pointer("/commit/author/date").or_else(|| v.get("created")),
        "html_url": v.get("html_url"),
    })
}

pub fn compact_task(v: &Value) -> Value {
    json!({
        "id": v.get("id"),
        "run_number": v.get("run_number"),
        "name": v.get("name"),
        "title": v.get("display_title").or_else(|| v.get("workflow_name")),
        "status": v.get("status"),
        "conclusion": v.get("conclusion"),
        "event": v.get("event"),
        "branch": v.get("head_branch"),
        "sha": v.get("head_sha").and_then(Value::as_str).map(|s| s.chars().take(10).collect::<String>()),
        "html_url": v.get("html_url"),
        "started_at": v.get("started_at"),
        "stopped_at": v.get("stopped_at"),
    })
}

pub fn compact_notification(v: &Value) -> Value {
    json!({
        "id": v.get("id"),
        "unread": v.get("unread").and_then(Value::as_bool).unwrap_or(true),
        "title": v.get("subject").and_then(|s| s.get("title")),
        "type": v.get("subject").and_then(|s| s.get("type")),
        "state": v.get("subject").and_then(|s| s.get("state")),
        "url": v.get("subject").and_then(|s| s.get("url")),
        "html_url": v.get("subject").and_then(|s| s.get("html_url")),
        "repository": v.pointer("/repository/full_name"),
        "updated_at": v.get("updated_at"),
    })
}

pub fn user_blocking(config: &ForgejoConfig) -> Result<Value, ForgejoError> {
    let user = api_call_blocking(config, "GET", "user", None)?;
    Ok(json!({
        "login": user.get("login"),
        "full_name": user.get("full_name"),
        "email": user.get("email"),
        "html_url": user.get("html_url"),
        "avatar_url": user.get("avatar_url"),
        "is_admin": user.get("is_admin").and_then(Value::as_bool).unwrap_or(false),
    }))
}

/// All repositories visible to the configured account, newest updated first.
pub fn repos_blocking(config: &ForgejoConfig) -> Result<Vec<Value>, ForgejoError> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for page in 1..=10 {
        let path = format!("user/repos?limit=50&page={page}&sort=updated&order=desc");
        let value = api_call_blocking(config, "GET", &path, None)?;
        let Some(items) = value.as_array() else {
            break;
        };
        if items.is_empty() {
            break;
        }
        let count = items.len();
        for item in items {
            let compact = compact_repo(item);
            if let Some(full) = compact["full_name"].as_str() {
                if seen.insert(full.to_owned()) {
                    out.push(compact);
                }
            }
        }
        if count < 50 {
            break;
        }
    }
    Ok(out)
}

pub fn repo_lookup_blocking(
    config: &ForgejoConfig,
    owner: &str,
    repo: &str,
) -> Result<Option<Value>, ForgejoError> {
    if !valid_segment(owner) || !valid_segment(repo) {
        return Err(ForgejoError::Http("недопустимое имя репозитория".into()));
    }
    match api_call_blocking(config, "GET", &format!("repos/{owner}/{repo}"), None) {
        Ok(value) => Ok(Some(compact_repo(&value))),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Repository matched to an Ochag project by name (case-insensitive).
pub fn repo_for_project_blocking(
    config: &ForgejoConfig,
    project: &str,
) -> Result<Option<Value>, ForgejoError> {
    let clean: String = project
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if clean.is_empty() {
        return Ok(None);
    }
    let mut names = vec![clean.to_lowercase(), clean.clone()];
    names.dedup();
    for name in names {
        if let Some(repo) = repo_lookup_blocking(config, &config.username, &name)? {
            return Ok(Some(repo));
        }
    }
    Ok(None)
}

pub fn repo_overview_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let base = format!("repos/{owner}/{repo}");
    let info = api_call_blocking(config, "GET", &base, None)?;
    let issues = api_call_blocking(
        config,
        "GET",
        &format!("{base}/issues?state=open&type=issues&limit=10"),
        None,
    )
    .map(|value| {
        value
            .as_array()
            .map(|items| items.iter().map(compact_issue).collect::<Vec<_>>())
            .unwrap_or_default()
    })
    .unwrap_or_default();
    let pulls = api_call_blocking(
        config,
        "GET",
        &format!("{base}/pulls?state=open&limit=10"),
        None,
    )
    .map(|value| {
        value
            .as_array()
            .map(|items| items.iter().map(compact_issue).collect::<Vec<_>>())
            .unwrap_or_default()
    })
    .unwrap_or_default();
    let commits = api_call_blocking(config, "GET", &format!("{base}/commits?limit=5"), None)
        .map(|value| {
            value
                .as_array()
                .map(|items| items.iter().map(compact_commit).collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let actions = api_call_blocking(
        config,
        "GET",
        &format!("{base}/actions/tasks?limit=5"),
        None,
    )
    .map(|value| {
        value
            .get("workflow_runs")
            .and_then(Value::as_array)
            .or_else(|| value.as_array())
            .map(|items| items.iter().map(compact_task).collect::<Vec<_>>())
            .unwrap_or_default()
    })
    .unwrap_or_default();
    let branches = branches_blocking(config, full_repo).unwrap_or_default();
    let collaborators = collaborators_blocking(config, full_repo).unwrap_or_default();
    Ok(json!({
        "repo": compact_repo(&info),
        "issues": issues,
        "pulls": pulls,
        "commits": commits,
        "actions": actions,
        "branches": branches,
        "collaborators": collaborators,
    }))
}

pub fn issues_blocking(
    config: &ForgejoConfig,
    repo: Option<&str>,
    state: &str,
    kind: &str,
    limit: usize,
) -> Result<Vec<Value>, ForgejoError> {
    let state = match state {
        "closed" | "all" => state,
        _ => "open",
    };
    let kind = match kind {
        "pulls" | "all" => kind,
        _ => "issues",
    };
    let limit = limit.clamp(1, 100);
    let path = if let Some(full) = repo.filter(|value| !value.trim().is_empty()) {
        let (owner, name) = repo_parts(full)?;
        if kind == "pulls" {
            format!("repos/{owner}/{name}/pulls?state={state}&limit={limit}")
        } else {
            format!("repos/{owner}/{name}/issues?state={state}&type=issues&limit={limit}")
        }
    } else {
        format!("repos/issues/search?state={state}&type={kind}&limit={limit}")
    };
    let value = api_call_blocking(config, "GET", &path, None)?;
    Ok(value
        .as_array()
        .map(|items| items.iter().map(compact_issue).collect())
        .unwrap_or_default())
}

pub fn create_issue_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    title: &str,
    body: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 255 {
        return Err(ForgejoError::Http(
            "нужен заголовок задачи до 255 знаков".into(),
        ));
    }
    let payload = json!({"title": title, "body": body});
    let value = api_call_blocking(
        config,
        "POST",
        &format!("repos/{owner}/{repo}/issues"),
        Some(&payload),
    )?;
    Ok(compact_issue(&value))
}

pub fn comment_issue_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    number: i64,
    body: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if number <= 0 || body.trim().is_empty() {
        return Err(ForgejoError::Http(
            "нужен номер задачи и текст комментария".into(),
        ));
    }
    let payload = json!({"body": body});
    let value = api_call_blocking(
        config,
        "POST",
        &format!("repos/{owner}/{repo}/issues/{number}/comments"),
        Some(&payload),
    )?;
    Ok(json!({
        "id": value.get("id"),
        "html_url": value.get("html_url"),
        "body": value.get("body"),
        "created_at": value.get("created_at"),
    }))
}

pub fn notifications_blocking(
    config: &ForgejoConfig,
    limit: usize,
) -> Result<Vec<Value>, ForgejoError> {
    let limit = limit.clamp(1, 50);
    let value = api_call_blocking(
        config,
        "GET",
        &format!("notifications?status-types=unread&limit={limit}"),
        None,
    )?;
    Ok(value
        .as_array()
        .map(|items| items.iter().map(compact_notification).collect())
        .unwrap_or_default())
}

pub fn actions_blocking(
    config: &ForgejoConfig,
    full_repo: Option<&str>,
    limit: usize,
) -> Result<Vec<Value>, ForgejoError> {
    let limit = limit.clamp(1, 50);
    let Some(full_repo) = full_repo.filter(|value| !value.trim().is_empty()) else {
        return Err(ForgejoError::Http(
            "для списка запусков Actions нужен repo owner/name".into(),
        ));
    };
    let (owner, repo) = repo_parts(full_repo)?;
    let value = api_call_blocking(
        config,
        "GET",
        &format!("repos/{owner}/{repo}/actions/tasks?limit={limit}"),
        None,
    )?;
    Ok(value
        .get("workflow_runs")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .map(|items| items.iter().map(compact_task).collect())
        .unwrap_or_default())
}

fn encode_segment(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn valid_org_name(value: &str) -> bool {
    valid_segment(value) && value.len() <= 40
}

fn clean_opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

pub fn compact_user(v: &Value) -> Value {
    json!({
        "login": v.get("login"),
        "full_name": v.get("full_name"),
        "email": v.get("email"),
        "avatar_url": v.get("avatar_url"),
        "html_url": v.get("html_url"),
        "restricted": v.get("restricted").and_then(Value::as_bool).unwrap_or(false),
    })
}

pub fn compact_org(v: &Value) -> Value {
    json!({
        "id": v.get("id"),
        "username": v.get("username"),
        "full_name": v.get("full_name"),
        "description": v.get("description"),
        "website": v.get("website"),
        "location": v.get("location"),
        "visibility": v.get("visibility"),
        "avatar_url": v.get("avatar_url"),
    })
}

pub fn compact_team(v: &Value) -> Value {
    json!({
        "id": v.get("id"),
        "name": v.get("name"),
        "description": v.get("description"),
        "permission": v.get("permission"),
        "can_create_org_repo": v.get("can_create_org_repo").and_then(Value::as_bool),
        "includes_all_repositories": v.get("includes_all_repositories").and_then(Value::as_bool),
        "units_map": v.get("units_map"),
    })
}

pub fn compact_branch(v: &Value) -> Value {
    json!({
        "name": v.get("name"),
        "protected": v.get("protected").and_then(Value::as_bool).unwrap_or(false),
        "commit": {
            "sha": v.pointer("/commit/id").and_then(Value::as_str).or_else(|| v.pointer("/commit/sha").and_then(Value::as_str)),
            "message": v.pointer("/commit/message").and_then(Value::as_str).map(|m| first_line(m, 160)),
            "url": v.pointer("/commit/url"),
        },
        "user_can_push": v.get("user_can_push").and_then(Value::as_bool),
        "user_can_merge": v.get("user_can_merge").and_then(Value::as_bool),
    })
}

fn compact_items(value: Value, compact: fn(&Value) -> Value) -> Vec<Value> {
    value
        .as_array()
        .map(|items| items.iter().map(compact).collect())
        .unwrap_or_default()
}

pub fn user_orgs_blocking(config: &ForgejoConfig) -> Result<Vec<Value>, ForgejoError> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // `user/orgs` needs read:organization; restricted owner tokens can still read the public /orgs list.
    let mut endpoint = "user/orgs";
    for page in 1..=10 {
        let value = match api_call_blocking(
            config,
            "GET",
            &format!("{endpoint}?limit=50&page={page}"),
            None,
        ) {
            Ok(value) => value,
            Err(ForgejoError::HttpStatus(403, _)) if endpoint == "user/orgs" => {
                endpoint = "orgs";
                api_call_blocking(
                    config,
                    "GET",
                    &format!("{endpoint}?limit=50&page={page}"),
                    None,
                )?
            }
            Err(error) => return Err(error),
        };
        let Some(items) = value.as_array() else {
            break;
        };
        if items.is_empty() {
            break;
        }
        let count = items.len();
        for item in items {
            let org = compact_org(item);
            if let Some(name) = org["username"].as_str() {
                if seen.insert(name.to_owned()) {
                    out.push(org);
                }
            }
        }
        if count < 50 {
            break;
        }
    }
    Ok(out)
}

pub fn org_get_blocking(config: &ForgejoConfig, org: &str) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let value = api_call_blocking(config, "GET", &format!("orgs/{org}"), None)?;
    Ok(compact_org(&value))
}

pub fn org_create_blocking(
    config: &ForgejoConfig,
    username: &str,
    payload: &Value,
) -> Result<Value, ForgejoError> {
    if !valid_org_name(username) {
        return Err(ForgejoError::Http(
            "имя организации: латиница, цифры, точка, дефис, подчёркивание".into(),
        ));
    }
    let mut body = payload.as_object().cloned().unwrap_or_default();
    body.insert("username".into(), json!(username));
    let value = api_call_blocking(config, "POST", "orgs", Some(&Value::Object(body)))?;
    Ok(compact_org(&value))
}

pub fn org_edit_blocking(
    config: &ForgejoConfig,
    org: &str,
    payload: &Value,
) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let value = api_call_blocking(config, "PATCH", &format!("orgs/{org}"), Some(payload))?;
    Ok(compact_org(&value))
}

pub fn org_rename_blocking(
    config: &ForgejoConfig,
    org: &str,
    new_name: &str,
) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) || !valid_org_name(new_name) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    api_call_blocking(
        config,
        "POST",
        &format!("orgs/{org}/rename"),
        Some(&json!({"new_name": new_name})),
    )?;
    Ok(json!({"from": org, "to": new_name}))
}

pub fn org_delete_blocking(config: &ForgejoConfig, org: &str) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    api_call_blocking(config, "DELETE", &format!("orgs/{org}"), None)?;
    Ok(json!({"ok": true, "org": org}))
}

pub fn org_members_blocking(config: &ForgejoConfig, org: &str) -> Result<Vec<Value>, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let value = api_call_blocking(config, "GET", &format!("orgs/{org}/members?limit=50"), None)?;
    Ok(compact_items(value, compact_user))
}

pub fn org_member_remove_blocking(
    config: &ForgejoConfig,
    org: &str,
    username: &str,
) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) || !valid_segment(username) {
        return Err(ForgejoError::Http(
            "недопустимое имя организации или пользователя".into(),
        ));
    }
    api_call_blocking(
        config,
        "DELETE",
        &format!("orgs/{org}/members/{username}"),
        None,
    )?;
    Ok(json!({"ok": true, "org": org, "username": username}))
}

pub fn org_teams_blocking(config: &ForgejoConfig, org: &str) -> Result<Vec<Value>, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let value = api_call_blocking(config, "GET", &format!("orgs/{org}/teams?limit=50"), None)?;
    Ok(compact_items(value, compact_team))
}

pub fn team_create_blocking(
    config: &ForgejoConfig,
    org: &str,
    payload: &Value,
) -> Result<Value, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let value = api_call_blocking(config, "POST", &format!("orgs/{org}/teams"), Some(payload))?;
    Ok(compact_team(&value))
}

pub fn team_delete_blocking(config: &ForgejoConfig, id: i64) -> Result<Value, ForgejoError> {
    if id <= 0 {
        return Err(ForgejoError::Http("нужен id команды".into()));
    }
    api_call_blocking(config, "DELETE", &format!("teams/{id}"), None)?;
    Ok(json!({"ok": true, "id": id}))
}

pub fn team_members_blocking(config: &ForgejoConfig, id: i64) -> Result<Vec<Value>, ForgejoError> {
    if id <= 0 {
        return Err(ForgejoError::Http("нужен id команды".into()));
    }
    let value = api_call_blocking(config, "GET", &format!("teams/{id}/members?limit=50"), None)?;
    Ok(compact_items(value, compact_user))
}

pub fn team_member_add_blocking(
    config: &ForgejoConfig,
    id: i64,
    username: &str,
) -> Result<Value, ForgejoError> {
    if id <= 0 || !valid_segment(username) {
        return Err(ForgejoError::Http("нужны id команды и username".into()));
    }
    api_call_blocking(
        config,
        "PUT",
        &format!("teams/{id}/members/{username}"),
        None,
    )?;
    Ok(json!({"ok": true, "team_id": id, "username": username}))
}

pub fn team_member_remove_blocking(
    config: &ForgejoConfig,
    id: i64,
    username: &str,
) -> Result<Value, ForgejoError> {
    if id <= 0 || !valid_segment(username) {
        return Err(ForgejoError::Http("нужны id команды и username".into()));
    }
    api_call_blocking(
        config,
        "DELETE",
        &format!("teams/{id}/members/{username}"),
        None,
    )?;
    Ok(json!({"ok": true, "team_id": id, "username": username}))
}

pub fn org_repos_blocking(config: &ForgejoConfig, org: &str) -> Result<Vec<Value>, ForgejoError> {
    if !valid_org_name(org) {
        return Err(ForgejoError::Http("недопустимое имя организации".into()));
    }
    let mut out = Vec::new();
    for page in 1..=10 {
        let value = api_call_blocking(
            config,
            "GET",
            &format!("orgs/{org}/repos?limit=50&page={page}"),
            None,
        )?;
        let Some(items) = value.as_array() else {
            break;
        };
        if items.is_empty() {
            break;
        }
        let count = items.len();
        out.extend(items.iter().map(compact_repo));
        if count < 50 {
            break;
        }
    }
    Ok(out)
}

pub fn repo_create_blocking(
    config: &ForgejoConfig,
    owner: Option<&str>,
    payload: &Value,
) -> Result<Value, ForgejoError> {
    let body = payload.as_object().cloned().unwrap_or_default();
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    if !valid_segment(name) {
        return Err(ForgejoError::Http(
            "имя репозитория: латиница, цифры, точка, дефис, подчёркивание".into(),
        ));
    }
    let path = match clean_opt(owner) {
        Some(owner) if owner != config.username => {
            if !valid_org_name(&owner) {
                return Err(ForgejoError::Http(
                    "недопустимый владелец-организация".into(),
                ));
            }
            format!("orgs/{owner}/repos")
        }
        _ => "user/repos".to_owned(),
    };
    let value = api_call_blocking(config, "POST", &path, Some(&Value::Object(body)))?;
    Ok(json!({
        "repo": compact_repo(&value),
        "owner": clean_opt(owner).unwrap_or_else(|| config.username.clone()),
    }))
}

pub fn repo_edit_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    payload: &Value,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let _ = payload;
    let value = api_call_blocking(
        config,
        "PATCH",
        &format!("repos/{owner}/{repo}"),
        Some(payload),
    )?;
    Ok(compact_repo(&value))
}

pub fn repo_delete_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    api_call_blocking(config, "DELETE", &format!("repos/{owner}/{repo}"), None)?;
    Ok(json!({"ok": true, "repo": full_repo}))
}

pub fn repo_transfer_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    new_owner: &str,
    team_ids: Option<&Vec<i64>>,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if !valid_segment(new_owner) {
        return Err(ForgejoError::Http("недопустимый новый владелец".into()));
    }
    let mut body = json!({"new_owner": new_owner});
    if let Some(team_ids) = team_ids {
        body["team_ids"] = json!(team_ids);
    }
    api_call_blocking(
        config,
        "POST",
        &format!("repos/{owner}/{repo}/transfer"),
        Some(&body),
    )?;
    Ok(json!({"ok": true, "from": full_repo, "new_owner": new_owner}))
}

pub fn repo_fork_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    organization: Option<&str>,
    name: Option<&str>,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let mut body = serde_json::Map::new();
    if let Some(organization) = clean_opt(organization) {
        if !valid_org_name(&organization) {
            return Err(ForgejoError::Http("недопустимая организация".into()));
        }
        body.insert("organization".into(), json!(organization));
    }
    if let Some(name) = clean_opt(name) {
        if !valid_segment(&name) {
            return Err(ForgejoError::Http("недопустимое имя репозитория".into()));
        }
        body.insert("name".into(), json!(name));
    }
    let value = api_call_blocking(
        config,
        "POST",
        &format!("repos/{owner}/{repo}/forks"),
        Some(&Value::Object(body)),
    )?;
    Ok(compact_repo(&value))
}

pub fn branches_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
) -> Result<Vec<Value>, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let value = api_call_blocking(
        config,
        "GET",
        &format!("repos/{owner}/{repo}/branches?limit=100"),
        None,
    )?;
    Ok(compact_items(value, compact_branch))
}

fn valid_branch(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 120
        && !value.starts_with('/')
        && !value.ends_with('/')
        && !value.contains("..")
        && !value.contains("//")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

pub fn branch_create_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    branch: &str,
    from_branch: Option<&str>,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if !valid_branch(branch) {
        return Err(ForgejoError::Http("недопустимое имя ветки".into()));
    }
    let mut body = json!({"new_branch_name": branch});
    if let Some(from) = clean_opt(from_branch) {
        if !valid_branch(&from) {
            return Err(ForgejoError::Http("недопустимая исходная ветка".into()));
        }
        body["old_branch_name"] = json!(from);
    }
    let value = api_call_blocking(
        config,
        "POST",
        &format!("repos/{owner}/{repo}/branches"),
        Some(&body),
    )?;
    Ok(json!({"ok": true, "branch": compact_branch(&value)}))
}

pub fn branch_delete_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    branch: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if !valid_branch(branch) {
        return Err(ForgejoError::Http("недопустимое имя ветки".into()));
    }
    api_call_blocking(
        config,
        "DELETE",
        &format!("repos/{owner}/{repo}/branches/{}", encode_segment(branch)),
        None,
    )?;
    Ok(json!({"ok": true, "branch": branch}))
}

pub fn collaborators_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
) -> Result<Vec<Value>, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    let value = api_call_blocking(
        config,
        "GET",
        &format!("repos/{owner}/{repo}/collaborators?limit=50"),
        None,
    )?;
    Ok(value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let mut user = compact_user(item);
                    if let Some(permissions) = item.get("permissions") {
                        user["permissions"] = permissions.clone();
                    }
                    user
                })
                .collect()
        })
        .unwrap_or_default())
}

pub fn collaborator_add_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    username: &str,
    permission: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if !valid_segment(username) {
        return Err(ForgejoError::Http("недопустимый пользователь".into()));
    }
    let permission = match permission {
        "read" | "write" | "admin" => permission,
        _ => "write",
    };
    api_call_blocking(
        config,
        "PUT",
        &format!("repos/{owner}/{repo}/collaborators/{username}"),
        Some(&json!({"permission": permission})),
    )?;
    Ok(json!({"ok": true, "username": username, "permission": permission}))
}

pub fn collaborator_remove_blocking(
    config: &ForgejoConfig,
    full_repo: &str,
    username: &str,
) -> Result<Value, ForgejoError> {
    let (owner, repo) = repo_parts(full_repo)?;
    if !valid_segment(username) {
        return Err(ForgejoError::Http("недопустимый пользователь".into()));
    }
    api_call_blocking(
        config,
        "DELETE",
        &format!("repos/{owner}/{repo}/collaborators/{username}"),
        None,
    )?;
    Ok(json!({"ok": true, "username": username}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_https_root_urls_only() {
        assert!(valid_url("https://git.navren.ru"));
        assert!(valid_url("https://git.example.ru:8443"));
        assert!(!valid_url("http://git.navren.ru"));
        assert!(!valid_url("https://user@git.navren.ru"));
        assert!(!valid_url("https://git.navren.ru/repo"));
        assert!(!valid_url("https://git.navren.ru/?x=1"));
    }

    #[test]
    fn reads_config_and_hides_password_in_public_settings() {
        let dir = std::env::temp_dir().join(format!(
            "ochag-forgejo-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("forgejo.json"),
            r#"{"url":"https://git.navren.ru/","username":"cheviiot","password":"secret-value","user_name":"Chev","user_email":"c@example.ru"}"#,
        )
        .unwrap();
        let config = load(&dir).unwrap().unwrap();
        assert_eq!(config.url, "https://git.navren.ru");
        let public = public_settings(Some(&config));
        assert_eq!(public["configured"], true);
        assert!(public.get("password").is_none());
        assert!(credentials_json(&config)["password"] == "secret-value");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
