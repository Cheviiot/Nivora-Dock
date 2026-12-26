//! Shared helpers for the `ochag` and `ochag-admin` binaries.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub type CliResult<T> = Result<T, Box<dyn Error>>;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Config {
    pub url: String,
    pub token: String,
    pub machine: String,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var("OCHAG_CONFIG") {
        return PathBuf::from(path);
    }
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join("ochag").join("config.json");
    }
    home_dir().join(".config").join("ochag").join("config.json")
}

pub fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".codex"))
}

pub fn opencode_home() -> PathBuf {
    std::env::var_os("OPENCODE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config").join("opencode"))
}

pub fn load_config() -> CliResult<Config> {
    let path = config_path();
    let raw = fs::read_to_string(&path).map_err(|_| {
        format!(
            "нет настроек {}. Сначала выполни: ochag enroll --url http://СЕРВЕР:8095 --machine ИМЯ",
            path.display()
        )
    })?;
    let raw = raw.trim_start_matches('\u{feff}');
    let config: Config = serde_json::from_str(raw)?;
    if config.url.trim().is_empty() || config.token.trim().is_empty() {
        return Err("в настройках нет url или token: выполни ochag enroll заново".into());
    }
    Ok(config)
}

pub fn save_config(config: &Config) -> CliResult<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(config)? + "\n";
    fs::write(&path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn stamp() -> String {
    use time::macros::format_description;
    const FORMAT: &[time::format_description::FormatItem<'_>] =
        format_description!("[year][month][day]-[hour][minute][second]");
    time::OffsetDateTime::now_utc()
        .format(FORMAT)
        .unwrap_or_else(|_| "backup".into())
}

pub fn backup_file(path: &Path) -> CliResult<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "config".into());
    let backup = path.with_file_name(format!("{name}.ochag-backup-{}", stamp()));
    fs::copy(path, &backup)
        .map_err(|e| format!("не удалось сохранить копию {}: {e}", path.display()))?;
    Ok(Some(backup))
}

pub fn write_with_backup(path: &Path, content: &str) -> CliResult<Option<PathBuf>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let backup = backup_file(path)?;
    let tmp = path.with_file_name(format!(
        ".{}.ochag-tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(backup)
}

fn toml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

/// Insert or replace `[mcp_servers.ochag]` in Codex `config.toml`, preserving all other lines.
pub fn patch_codex_config(content: &str, mcp_url: &str, token: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut skipping = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            skipping = trimmed == "[mcp_servers.ochag]";
        }
        if !skipping {
            kept.push(line);
        }
    }
    let mut out = kept.join("\n").trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&format!(
        "[mcp_servers.ochag]\nurl = {}\nhttp_headers = {{ Authorization = {} }}\n",
        toml_string(mcp_url),
        toml_string(&format!("Bearer {token}"))
    ));
    out
}

/// Insert or replace `mcp.servers.ochag` in `opencode.json`, preserving other settings.
pub fn patch_opencode_config(content: &str, mcp_url: &str, token: &str) -> CliResult<String> {
    let raw = content.trim().trim_start_matches('\u{feff}');
    let mut root: Value = if raw.is_empty() {
        json!({})
    } else {
        serde_json::from_str(raw).map_err(|e| {
            format!("opencode.json не разобран как JSON ({e}). Файл не тронут; поправь его вручную в JSON или JSONC без комментариев.")
        })?
    };
    if !root.is_object() {
        return Err("opencode.json должен содержать JSON-объект".into());
    }
    let object = root.as_object_mut().unwrap();
    let mcp = object.entry("mcp".to_owned()).or_insert_with(|| json!({}));
    if !mcp.is_object() {
        return Err("в opencode.json поле mcp не объект: файл не тронут".into());
    }
    let servers = mcp
        .as_object_mut()
        .unwrap()
        .entry("servers".to_owned())
        .or_insert_with(|| json!({}));
    if !servers.is_object() {
        return Err("в opencode.json поле mcp.servers не объект: файл не тронут".into());
    }
    servers.as_object_mut().unwrap().insert(
        "ochag".to_owned(),
        json!({
            "type": "remote",
            "url": mcp_url,
            "oauth": false,
            "headers": { "Authorization": format!("Bearer {token}") }
        }),
    );
    Ok(serde_json::to_string_pretty(&root)? + "\n")
}

pub struct Client {
    http: reqwest::blocking::Client,
    pub url: String,
    pub token: Option<String>,
}

impl Client {
    pub fn new(url: &str, token: Option<&str>) -> CliResult<Self> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(format!("ochag-client/{}", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            url: url.trim_end_matches('/').to_owned(),
            token: token.filter(|value| !value.is_empty()).map(str::to_owned),
        })
    }

    pub fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> CliResult<Value> {
        let url = format!("{}{}", self.url, path);
        let mut request = self.http.request(method, &url);
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .map_err(|e| format!("Очаг недоступен по {url}: {e}"))?;
        let status = response.status();
        let text = response.text()?;
        let value: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"error": text}));
        if !status.is_success() {
            let error = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("ошибка сервера");
            return Err(format!("HTTP {status}: {error}").into());
        }
        Ok(value)
    }

    pub fn get(&self, path: &str) -> CliResult<Value> {
        self.request(reqwest::Method::GET, path, None)
    }

    pub fn post(&self, path: &str, body: &Value) -> CliResult<Value> {
        self.request(reqwest::Method::POST, path, Some(body))
    }
}

pub struct ForgejoLocal {
    pub url: String,
    pub host: String,
    pub username: String,
    pub user_name: String,
    pub user_email: String,
}

pub fn forgejo_state_path() -> PathBuf {
    config_path()
        .parent()
        .map(|dir| dir.join("forgejo.json"))
        .unwrap_or_else(|| {
            home_dir()
                .join(".config")
                .join("ochag")
                .join("forgejo.json")
        })
}

fn git_config(args: &[&str]) -> Option<std::process::Output> {
    std::process::Command::new("git")
        .arg("config")
        .arg("--global")
        .args(args)
        .output()
        .ok()
}

pub fn forgejo_setup(config: &Config) -> CliResult<String> {
    let client = Client::new(&config.url, Some(&config.token))?;
    let metadata = client.get("/api/forgejo")?;
    if !metadata["configured"].as_bool().unwrap_or(false) {
        let _ = std::fs::remove_file(forgejo_state_path());
        return Ok("Forgejo не настроен в Очаге.".into());
    }
    let url = metadata["url"]
        .as_str()
        .unwrap_or("")
        .trim_end_matches('/')
        .to_owned();
    if !url.starts_with("https://") {
        return Err("Очаг вернул недопустимый адрес Forgejo".into());
    }
    let host = url
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_owned();
    if host.is_empty() || host.contains('@') {
        return Err("Очаг вернул недопустимый адрес Forgejo".into());
    }
    let local = ForgejoLocal {
        url: url.clone(),
        host: host.clone(),
        username: metadata["username"].as_str().unwrap_or("").to_owned(),
        user_name: metadata["user_name"].as_str().unwrap_or("").to_owned(),
        user_email: metadata["user_email"].as_str().unwrap_or("").to_owned(),
    };
    let state_path = forgejo_state_path();
    write_with_backup(
        &state_path,
        &(serde_json::to_string_pretty(&json!({
            "url": local.url, "username": local.username,
            "user_name": local.user_name, "user_email": local.user_email
        }))? + "\n"),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&state_path, std::fs::Permissions::from_mode(0o600));
    }
    let key = format!("credential.https://{host}.helper");
    let _ = git_config(&["--replace-all", &key, ""]);
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "ochag".into());
    let executable = if exe.contains(' ') {
        format!("\"{exe}\"")
    } else {
        exe
    };
    let helper = format!("!{executable} forgejo credential");
    if git_config(&["--add", &key, &helper]).is_none() {
        return Ok(format!(
            "Forgejo {host} сохранён; Git не найден, credential helper не установлен."
        ));
    }
    for (key, value) in [
        ("user.name", local.user_name.as_str()),
        ("user.email", local.user_email.as_str()),
    ] {
        if value.is_empty() {
            continue;
        }
        let current = git_config(&["--get", key]);
        if current.is_some_and(|out| !out.status.success()) {
            let _ = git_config(&["--replace-all", key, value]);
        }
    }
    Ok(format!(
        "Forgejo {host}: Git credential helper настроен через Очаг."
    ))
}

pub fn forgejo_status(config: &Config) -> CliResult<String> {
    let client = Client::new(&config.url, Some(&config.token))?;
    let metadata = client.get("/api/forgejo")?;
    if !metadata["configured"].as_bool().unwrap_or(false) {
        return Ok("Forgejo не настроен в Очаге.".into());
    }
    let host = metadata["url"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_owned();
    let key = format!("credential.https://{host}.helper");
    let installed = git_config(&["--get-all", &key])
        .map(|out| String::from_utf8_lossy(&out.stdout).contains("forgejo credential"))
        .unwrap_or(false);
    Ok(format!(
        "Forgejo: {host}; аккаунт {}; credential helper {}.",
        metadata["username"].as_str().unwrap_or("—"),
        if installed {
            "установлен"
        } else {
            "не установлен (ochag forgejo setup)"
        }
    ))
}

pub fn forgejo_credential(config: &Config, action: &str) -> CliResult<()> {
    use std::io::{BufRead, Write};
    if action != "get" {
        return Ok(());
    }
    let mut fields = std::collections::HashMap::new();
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.to_owned(), value.to_owned());
        }
    }
    let raw = std::fs::read_to_string(forgejo_state_path()).unwrap_or_default();
    let state: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
    let url = state["url"].as_str().unwrap_or("");
    let expected = url
        .strip_prefix("https://")
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if expected.is_empty()
        || fields.get("protocol").map(|v| v.as_str()) != Some("https")
        || fields.get("host").map(|v| v.to_lowercase()).as_deref() != Some(expected.as_str())
    {
        return Ok(());
    }
    let client = Client::new(&config.url, Some(&config.token))?;
    let creds = client.get("/api/forgejo/credentials")?;
    let username = creds["username"].as_str().unwrap_or("");
    let password = creds["password"].as_str().unwrap_or("");
    if username.is_empty() || password.is_empty() {
        return Err("Очаг вернул пустые учётные данные Forgejo".into());
    }
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "username={username}")?;
    writeln!(stdout, "password={password}")?;
    writeln!(stdout)?;
    Ok(())
}

/// Install or update Ochag hook entries in Codex `hooks.json`, replacing old agentboard/sota hooks.
pub fn patch_codex_hooks(content: &str, command: &str) -> Result<String, String> {
    let mut root: Value = if content.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(content.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("hooks.json не разобран как JSON: {error}"))?
    };
    let object = root
        .as_object_mut()
        .ok_or_else(|| "hooks.json должен содержать JSON-объект".to_owned())?;
    let hooks = object
        .entry("hooks".to_owned())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "поле hooks в hooks.json не объект".to_owned())?;
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PostToolUse",
        "Stop",
        "SessionEnd",
    ] {
        let mut kept: Vec<Value> = hooks
            .get(event)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|group| {
                !group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items.iter().any(|hook| {
                            let text = hook.get("command").and_then(Value::as_str).unwrap_or("");
                            text.contains("ochag hook")
                                || text.contains("agentboard")
                                || text.contains("sota.py")
                        })
                    })
                    .unwrap_or(false)
            })
            .collect();
        let entry = vec![json!({
            "type": "command",
            "command": command,
            "timeout": 10
        })];
        if !kept.is_empty() {
            // Keep unrelated hooks after ours.
            let mut all = vec![json!({"hooks": entry})];
            all.append(&mut kept);
            hooks.insert(event.to_owned(), Value::Array(all));
        } else {
            hooks.insert(
                event.to_owned(),
                Value::Array(vec![json!({"hooks": entry})]),
            );
        }
    }
    Ok(serde_json::to_string_pretty(&root).map_err(|error| error.to_string())? + "\n")
}

/// Hook entrypoint for Codex/Claude/Cursor: reads the hook JSON from stdin and sends the event.
pub fn run_hook(config: &Config, tool: &str) -> CliResult<()> {
    use std::io::Read;
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    let payload: Value = serde_json::from_str(&raw)?;
    let name = payload
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !matches!(
        name,
        "SessionStart" | "UserPromptSubmit" | "PostToolUse" | "Stop" | "SessionEnd"
    ) {
        return Ok(());
    }
    let session_id = payload
        .get("session_id")
        .or_else(|| payload.get("conversation_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if session_id.is_empty() {
        return Ok(());
    }
    let cwd = payload
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        });
    let mut files: Vec<String> = Vec::new();
    for pointer in [
        "/tool_input/file_path",
        "/tool_input/path",
        "/file_path",
        "/path",
    ] {
        if let Some(path) = payload.pointer(pointer).and_then(Value::as_str) {
            files.push(path.to_owned());
        }
    }
    let prompt = payload
        .get("prompt_full")
        .or_else(|| payload.get("prompt"))
        .and_then(Value::as_str)
        .map(|value| value.chars().take(600).collect::<String>());
    let event = json!({
        "event": name,
        "session_id": session_id,
        "cwd": cwd,
        "prompt_full": prompt,
        "files": files,
    });
    let client = Client::new(&config.url, Some(&config.token))?;
    let answer = match client.post("/api/hook", &json!({"tool": tool, "event": event})) {
        Ok(answer) => answer,
        Err(_) => return Ok(()),
    };
    let context = answer.get("context").and_then(Value::as_str).unwrap_or("");
    if !context.is_empty() {
        let mut output =
            json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": context}});
        if tool == "cursor" {
            output["additional_context"] = json!(context);
        }
        println!("{}", serde_json::to_string(&output)?);
    }
    Ok(())
}

pub fn enroll(url: &str, machine: &str, code: Option<&str>) -> CliResult<(Config, Value)> {
    let client = Client::new(url, None)?;
    let mut body = json!({
        "machine": machine,
        "hostname": std::env::var("HOSTNAME").unwrap_or_default(),
        "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    });
    if let Some(code) = code.filter(|value| !value.is_empty()) {
        body["code"] = json!(code);
    }
    let response = client.post("/api/enroll", &body)?;
    let token = response
        .get("token")
        .and_then(Value::as_str)
        .ok_or("сервер не вернул token")?
        .to_owned();
    let config = Config {
        url: client.url.clone(),
        token,
        machine: machine.to_owned(),
    };
    save_config(&config)?;
    Ok((config, response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_patch_replaces_only_its_block_and_keeps_other_config() {
        let original = r#"model = "gpt-x"

[mcp_servers.sota]
command = "python"

[mcp_servers.ochag]
url = "http://old/mcp"
http_headers = { Authorization = "Bearer old" }

[projects."/work"]
trust_level = "trusted"
"#;
        let patched = patch_codex_config(original, "http://new/mcp", "ochag_new");
        assert!(patched.contains("model = \"gpt-x\""));
        assert!(patched.contains("[mcp_servers.sota]\ncommand = \"python\""));
        assert!(patched.contains("[projects.\"/work\"]\ntrust_level = \"trusted\""));
        assert!(patched.contains("[mcp_servers.ochag]\nurl = \"http://new/mcp\""));
        assert!(patched.contains("Authorization = \"Bearer ochag_new\""));
        assert!(!patched.contains("old"));
        assert_eq!(patched.matches("[mcp_servers.ochag]").count(), 1);
    }

    #[test]
    fn codex_hooks_patch_installs_events_and_keeps_other_hooks() {
        let original = r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"other-tool"}]},{"hooks":[{"type":"command","command":"old sota.py hook"}]}]}}"#;
        let patched = patch_codex_hooks(original, "\"ochag\" hook --tool codex").unwrap();
        let value: Value = serde_json::from_str(&patched).unwrap();
        for event in [
            "SessionStart",
            "UserPromptSubmit",
            "PostToolUse",
            "Stop",
            "SessionEnd",
        ] {
            let items = value["hooks"][event].as_array().unwrap();
            assert!(items.iter().any(|group| {
                group["hooks"][0]["command"]
                    .as_str()
                    .unwrap()
                    .contains("ochag\" hook --tool codex")
            }));
        }
        let start = value["hooks"]["SessionStart"].as_array().unwrap();
        assert!(
            start
                .iter()
                .any(|group| group["hooks"][0]["command"] == "other-tool")
        );
        assert!(!patched.contains("old sota.py hook"));
    }

    #[test]
    fn opencode_patch_preserves_servers_and_providers() {
        let original = r#"{"provider":{"openai":{}},"mcp":{"servers":{"other":{"type":"local","command":["x"]}}}}"#;
        let patched = patch_opencode_config(original, "http://new/mcp", "tok").unwrap();
        let value: Value = serde_json::from_str(&patched).unwrap();
        assert_eq!(value["provider"]["openai"], json!({}));
        assert_eq!(value["mcp"]["servers"]["other"]["command"], json!(["x"]));
        assert_eq!(value["mcp"]["servers"]["ochag"]["type"], "remote");
        assert_eq!(value["mcp"]["servers"]["ochag"]["url"], "http://new/mcp");
        assert_eq!(
            value["mcp"]["servers"]["ochag"]["headers"]["Authorization"],
            "Bearer tok"
        );
        assert!(patch_opencode_config("{\"mcp\": []}", "u", "t").is_err());
        assert!(patch_opencode_config("не json", "u", "t").is_err());
    }
}
