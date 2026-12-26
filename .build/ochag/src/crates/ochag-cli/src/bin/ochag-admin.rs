use clap::{Parser, Subcommand};
use ochag_cli::CliResult;
use ochag_store::Store;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "ochag-admin",
    version,
    about = "Администрирование Очага: токены и резервные копии"
)]
struct Admin {
    /// Каталог данных Очага (там ochag.db)
    #[arg(long, env = "OCHAG_DATA", default_value = "/data", global = true)]
    data: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Управление токенами машин
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// Сделать онлайн-копию базы SQLite
    Backup { path: PathBuf },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Создать токен машины и показать его один раз
    Create {
        machine: String,
        #[arg(long, default_value = "agent")]
        scope: String,
        #[arg(long)]
        note: Option<String>,
    },
    /// Список токенов без секретов
    List,
    /// Отозвать токен по id
    Revoke { id: i64 },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("ошибка: {error}");
        std::process::exit(1);
    }
}

fn valid_machine(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    value.chars().count() <= 60
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn run() -> CliResult<()> {
    let admin = Admin::parse();
    std::fs::create_dir_all(&admin.data)?;
    let store = Store::open(admin.data.join("ochag.db")).map_err(|e| e.to_string())?;
    match admin.command {
        Command::Token { command } => {
            match command {
                TokenCommand::Create {
                    machine,
                    scope,
                    note,
                } => {
                    if !valid_machine(&machine) {
                        return Err("machine: латиница, цифры, точка, дефис или подчёркивание, до 60 знаков".into());
                    }
                    if !matches!(scope.as_str(), "agent" | "admin") {
                        return Err("scope: допустимы agent или admin".into());
                    }
                    let (id, token) = store
                        .create_token(&machine, &scope, note.as_deref())
                        .map_err(|e| e.to_string())?;
                    println!(
                        "Токен #{id} для машины {machine} (scope {scope}). Показывается один раз:"
                    );
                    println!("{token}");
                    println!("В конфиг MCP: Authorization: Bearer {token}");
                    Ok(())
                }
                TokenCommand::List => {
                    let tokens = store.tokens().map_err(|e| e.to_string())?;
                    if tokens.is_empty() {
                        println!("Токенов нет.");
                    }
                    for token in tokens {
                        println!(
                            "#{:<4} {:<16} {:<6} создан {} · использован {} · отозван {} · {}",
                            token.id,
                            token.machine,
                            token.scope,
                            &token.created_at[..16],
                            token
                                .last_used_at
                                .as_deref()
                                .map(|v| &v[..16])
                                .unwrap_or("—"),
                            token.revoked_at.is_some(),
                            token.note.as_deref().unwrap_or("")
                        );
                    }
                    Ok(())
                }
                TokenCommand::Revoke { id } => {
                    if store.revoke_token(id).map_err(|e| e.to_string())? {
                        println!("Токен #{id} отозван.");
                    } else {
                        println!("Активного токена #{id} нет (уже отозван или не существовал).");
                    }
                    Ok(())
                }
            }
        }
        Command::Backup { path } => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            store.backup(&path).map_err(|e| e.to_string())?;
            println!("Копия базы: {}", path.display());
            Ok(())
        }
    }
}
