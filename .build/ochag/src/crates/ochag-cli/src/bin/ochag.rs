use clap::{Parser, Subcommand};
use ochag_cli::{
    CliResult, Client, codex_home, config_path, enroll, load_config, opencode_home,
    patch_codex_config, patch_opencode_config, write_with_backup,
};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "ochag",
    version,
    about = "Подключение машин и настройка Codex и OpenCode для Очага"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Получить токен машины и сохранить настройки (нужен приватный адрес: LAN или Tailscale)
    Enroll {
        /// Адрес Очага, например http://100.104.216.12:8095
        #[arg(long)]
        url: String,
        /// Имя машины; по умолчанию имя хоста
        #[arg(long)]
        machine: Option<String>,
        /// Общий код подключения, если сервер в режиме code
        #[arg(long)]
        code: Option<String>,
    },
    /// Показать состояние подключения и памяти
    Status,
    /// Прописать MCP-сервер Очага в ~/.codex/config.toml
    SetupCodex {
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Прописать MCP-сервер Очага в ~/.config/opencode/opencode.json
    SetupOpencode {
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Готовые файлы правил агентов с сервера Очага
    Rules {
        #[command(subcommand)]
        command: RulesCommand,
    },
    /// Доступ к Forgejo через Очаг
    Forgejo {
        #[command(subcommand)]
        command: ForgejoCommand,
    },
    /// Обработчик хука Codex: JSON события на stdin, контекст Очага в stdout
    Hook {
        #[arg(long, default_value = "codex")]
        tool: String,
    },
}

#[derive(Subcommand)]
enum ForgejoCommand {
    /// Настроить Git credential helper для Forgejo
    Setup,
    /// Показать состояние доступа Forgejo
    Status,
    /// Внутренняя команда Git credential helper
    Credential { action: String },
}

#[derive(Subcommand)]
enum RulesCommand {
    /// Получить готовый файл правил для агента
    Pull {
        #[arg(long, default_value = "codex")]
        agent: String,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        path: Option<PathBuf>,
    },
}

fn default_machine() -> String {
    let raw = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "machine".into());
    let short = raw.split('.').next().unwrap_or("machine").to_lowercase();
    let clean: String = short
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(60)
        .collect();
    if clean.is_empty() {
        "machine".into()
    } else {
        clean
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("ошибка: {error}");
        std::process::exit(1);
    }
}

fn run() -> CliResult<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Enroll { url, machine, code } => {
            let machine = machine.unwrap_or_else(default_machine);
            let (config, response) = enroll(&url, &machine, code.as_deref()).map_err(|error| {
                format!("{error}. Проверь, что запрос идёт из приватной сети, а выдача токенов не выключена.")
            })?;
            println!("Машина {} подключена к {}.", config.machine, config.url);
            println!(
                "Токен (показывается один раз, сохранён в {}):",
                config_path().display()
            );
            println!("{}\n", config.token);
            if let Some(opencode) = response.pointer("/config/opencode") {
                println!("OpenCode (ochag setup-opencode сделает это сам):");
                println!("{}\n", serde_json::to_string_pretty(opencode)?);
            }
            if let Some(codex) = response.pointer("/config/codex").and_then(|v| v.as_str()) {
                println!("Codex (ochag setup-codex сделает это сам):");
                println!("{codex}");
            }
            println!("Дальше: ochag setup-codex && ochag setup-opencode && ochag status");
            Ok(())
        }
        Command::Status => {
            let config = load_config()?;
            let client = Client::new(&config.url, Some(&config.token))?;
            let me = client.get("/api/me")?;
            let stats = &me["stats"];
            println!(
                "Очаг {} · машина {}",
                me["version"].as_str().unwrap_or("?"),
                me["machine"].as_str().unwrap_or(&config.machine)
            );
            println!("Сервер: {}", client.url);
            println!(
                "Память: активных {}, всего {}, проектов {}",
                stats["active"], stats["total"], stats["projects"]
            );
            println!(
                "Поиск: {}",
                if me["semantic"].as_bool().unwrap_or(false) {
                    format!("смысловой ({})", me["model"].as_str().unwrap_or("модель"))
                } else {
                    "полнотекстовый (модель не загружена)".into()
                }
            );
            println!("MCP: {}/mcp", client.url);
            Ok(())
        }
        Command::SetupCodex { path } => {
            let config = load_config()?;
            let path = path.unwrap_or_else(|| codex_home().join("config.toml"));
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            let mcp_url = format!("{}/mcp", config.url.trim_end_matches('/'));
            let patched = patch_codex_config(&current, &mcp_url, &config.token);
            let backup = write_with_backup(&path, &patched)?;
            println!("Codex настроен: {}", path.display());
            if let Some(backup) = backup {
                println!("Прежний файл сохранён: {}", backup.display());
            }
            let hooks_path = path.with_file_name("hooks.json");
            let current_hooks = std::fs::read_to_string(&hooks_path).unwrap_or_default();
            let exe = std::env::current_exe()?;
            let command = format!("\"{}\" hook --tool codex", exe.to_string_lossy());
            let hooks_json = ochag_cli::patch_codex_hooks(&current_hooks, &command)
                .map_err(|error| format!("hooks.json: {error}"))?;
            let hooks_backup = write_with_backup(&hooks_path, &hooks_json)?;
            println!("Хуки Codex установлены: {}", hooks_path.display());
            if let Some(backup) = hooks_backup {
                println!("Прежние хуки сохранены: {}", backup.display());
            }
            println!("Дальше: ochag rules pull --agent codex");
            Ok(())
        }
        Command::SetupOpencode { path } => {
            let config = load_config()?;
            let path = path.unwrap_or_else(|| opencode_home().join("opencode.json"));
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            let mcp_url = format!("{}/mcp", config.url.trim_end_matches('/'));
            let patched = patch_opencode_config(&current, &mcp_url, &config.token)?;
            let backup = write_with_backup(&path, &patched)?;
            println!("OpenCode настроен: {}", path.display());
            if let Some(backup) = backup {
                println!("Прежний файл сохранён: {}", backup.display());
            }
            println!("Дальше: ochag rules pull --agent opencode");
            Ok(())
        }
        Command::Hook { tool } => {
            if let Ok(config) = load_config() {
                let _ = ochag_cli::run_hook(&config, &tool);
            }
            Ok(())
        }
        Command::Forgejo { command } => {
            let config = load_config()?;
            match command {
                ForgejoCommand::Setup => {
                    println!("{}", ochag_cli::forgejo_setup(&config)?);
                }
                ForgejoCommand::Status => {
                    println!("{}", ochag_cli::forgejo_status(&config)?);
                }
                ForgejoCommand::Credential { action } => {
                    ochag_cli::forgejo_credential(&config, &action)?;
                }
            }
            Ok(())
        }
        Command::Rules {
            command: RulesCommand::Pull { agent, host, path },
        } => {
            if !["codex", "opencode", "claude", "cursor"].contains(&agent.as_str()) {
                return Err("agent: допустимы codex, opencode, claude или cursor".into());
            }
            let config = load_config()?;
            let host = host.unwrap_or_else(|| {
                config
                    .machine
                    .split('-')
                    .next()
                    .unwrap_or(&config.machine)
                    .to_owned()
            });
            if host.is_empty()
                || host.len() > 40
                || !host
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err("host: строчные латинские буквы, цифры и дефис".into());
            }
            let client = Client::new(&config.url, Some(&config.token))?;
            let built = client.get(&format!("/api/rules/build?host={host}&agent={agent}"))?;
            let text = built["text"]
                .as_str()
                .ok_or("сервер не вернул текст правил")?;
            let path = path.unwrap_or_else(|| match agent.as_str() {
                "codex" => codex_home().join("AGENTS.md"),
                "opencode" => opencode_home().join("AGENTS.md"),
                "claude" => ochag_cli::home_dir().join(".claude").join("CLAUDE.md"),
                _ => ochag_cli::home_dir()
                    .join(".cursor")
                    .join("rules")
                    .join("ochag.mdc"),
            });
            let backup = write_with_backup(&path, text)?;
            println!(
                "Правила {host}/{agent} записаны: {} (sha256 {}…)",
                path.display(),
                built["sha"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(12)
                    .collect::<String>()
            );
            if let Some(backup) = backup {
                println!("Прежний файл сохранён: {}", backup.display());
            }
            Ok(())
        }
    }
}
