use ochag_embed::E5Embedder;
use ochag_server::{AppState, VERSION, router};
use ochag_store::Store;
use std::env;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    if std::env::args().any(|arg| arg == "--healthcheck") {
        std::process::exit(if healthcheck() { 0 } else { 1 });
    }
    if let Err(error) = run().await {
        eprintln!("Очаг не запустился: {error}");
        std::process::exit(1);
    }
}

/// `ochag-server --healthcheck`: GET /api/health over loopback; used by the container healthcheck.
fn healthcheck() -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let address = env::var("OCHAG_HEALTHCHECK_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let Ok(socket_addr) = address.parse() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream
        .write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = [0u8; 96];
    let Ok(read) = stream.read(&mut buf) else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..read]);
    head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = PathBuf::from(env::var("OCHAG_DATA").unwrap_or_else(|_| "/data".into()));
    std::fs::create_dir_all(&data_dir)?;
    let bind = env::var("OCHAG_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let model_dir = PathBuf::from(
        env::var("OCHAG_MODEL_DIR").unwrap_or_else(|_| "/models/multilingual-e5-small".into()),
    );
    let semantic_enabled = env::var("OCHAG_EMBED").map(|v| v != "0").unwrap_or(true);

    let store = Store::open(data_dir.join("ochag.db"))?;
    let state = if semantic_enabled && model_dir.join("model_quantized.onnx").is_file() {
        match E5Embedder::from_dir(&model_dir) {
            Ok(embedder) => {
                eprintln!(
                    "Очаг: смысловой поиск включён ({})",
                    ochag_core::EMBED_MODEL
                );
                AppState::new(store, data_dir).with_embedder(Arc::new(embedder))
            }
            Err(error) => {
                eprintln!(
                    "Очаг: модель не загружена, работает только полнотекстовый поиск: {error}"
                );
                AppState::new(store, data_dir)
            }
        }
    } else {
        eprintln!("Очаг: модель эмбеддингов не найдена, работает только полнотекстовый поиск");
        AppState::new(store, data_dir)
    };

    let web_port = env::var("OCHAG_WEB_PORT")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port > 0);
    let mut state = state;
    if web_port.is_some() {
        state = state.with_web_access();
    }
    if state.semantic() {
        spawn_embedding_worker(state.clone());
    }
    spawn_backup_worker(state.clone());

    if let Some(port) = web_port {
        let web_listener = TcpListener::bind(("0.0.0.0", port)).await?;
        eprintln!("Очаг: доверенный веб-доступ слушает 0.0.0.0:{port}");
        let web_app = ochag_server::web_router(state.clone());
        tokio::spawn(async move {
            if let Err(error) = axum::serve(web_listener, web_app.into_make_service()).await {
                eprintln!("Очаг: веб-доступ остановлен: {error}");
            }
        });
    }
    let app = router(state);
    let listener = TcpListener::bind(&bind).await?;
    eprintln!("Очаг {VERSION} слушает {bind}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    eprintln!("Очаг остановлен");
    Ok(())
}

/// Stop accepting connections on Ctrl-C or SIGTERM (container stop) so SQLite closes cleanly.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

/// Daily online SQLite backup with 14-day rotation plus a daily librarian scan event.
fn spawn_backup_worker(state: AppState) {
    tokio::spawn(async move {
        loop {
            let store = Arc::clone(&state.store);
            let data_dir = Arc::clone(&state.data_dir);
            let result =
                tokio::task::spawn_blocking(move || run_daily_maintenance(&store, &data_dir)).await;
            match result {
                Ok(Ok(Some(path))) => {
                    eprintln!("Очаг: сделана суточная копия базы: {}", path.display())
                }
                Ok(Err(error)) => eprintln!("Очаг: ошибка суточной копии: {error}"),
                Err(error) => eprintln!("Очаг: фоновая копия упала: {error}"),
                _ => {}
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

/// Make today's online backup once per day, keep the 14 newest copies and
/// record the read-only librarian scan in the event feed.
fn run_daily_maintenance(store: &Store, data_dir: &Path) -> Result<Option<PathBuf>, String> {
    use time::macros::format_description;
    const FORMAT: &[time::format_description::FormatItem<'_>] =
        format_description!("[year]-[month]-[day]");
    let day = time::OffsetDateTime::now_utc()
        .format(FORMAT)
        .unwrap_or_else(|_| "unknown".into());
    let folder = data_dir.join("backups");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(format!("ochag-{day}.db"));
    if target.exists() {
        return Ok(None);
    }
    let tmp = folder.join(format!("ochag-{day}.tmp"));
    store.backup(&tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    // Keep the 14 newest daily copies.
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("ochag-") && name.ends_with(".db"))
        })
        .collect();
    files.sort();
    if files.len() > 14 {
        for old in &files[..files.len() - 14] {
            let _ = std::fs::remove_file(old);
        }
    }
    // Librarian scan for the feed (read-only, no automatic changes).
    if let Ok(attention) = store.attention(None, 20) {
        let duplicates = attention["duplicates"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0);
        let stale = attention["old_state"].as_array().map(Vec::len).unwrap_or(0);
        let unused = attention["unused"].as_array().map(Vec::len).unwrap_or(0);
        let _ = store.log_system_event(
            "librarian.scan",
            None,
            None,
            "server",
            None,
            &format!(
                "ежедневный обход памяти: похожих пар {duplicates}, устаревших состояний {stale}, неиспользованных {unused}"
            ),
        );
    }
    Ok(Some(target))
}

/// A small background loop: embed new and edited memories in batches of eight,
/// yielding between batches so search on the same CPU stays quick.
fn spawn_embedding_worker(state: AppState) {
    tokio::spawn(async move {
        loop {
            if let Some(embedder) = state.embedder.clone() {
                let store = Arc::clone(&state.store);
                let result = tokio::task::spawn_blocking(move || -> Result<usize, String> {
                    let mut total = 0usize;
                    loop {
                        let pending = store
                            .pending_embeddings(8)
                            .map_err(|error| error.to_string())?;
                        if pending.is_empty() {
                            break;
                        }
                        let texts: Vec<String> =
                            pending.iter().map(|(_, text)| text.clone()).collect();
                        let vectors = embedder
                            .embed_passages(&texts)
                            .map_err(|error| error.to_string())?;
                        let items: Vec<(String, Vec<f32>)> =
                            pending.into_iter().map(|(id, _)| id).zip(vectors).collect();
                        total += store
                            .set_embeddings(&items)
                            .map_err(|error| error.to_string())?;
                        if total >= 64 {
                            break;
                        }
                    }
                    Ok(total)
                })
                .await;
                match result {
                    Ok(Ok(count)) if count > 0 => {
                        eprintln!("Очаг: посчитано векторов памяти: {count}");
                    }
                    Ok(Err(error)) => eprintln!("Очаг: ошибка векторов: {error}"),
                    Err(error) => eprintln!("Очаг: фоновая задача векторов упала: {error}"),
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("ochag-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn daily_maintenance_backs_up_once_rotates_copies_and_logs_scan() {
        let dir = temp_dir("maint");
        let store = Store::open(dir.join("ochag.db")).unwrap();
        let folder = dir.join("backups");
        std::fs::create_dir_all(&folder).unwrap();
        for index in 0..16 {
            std::fs::write(
                folder.join(format!("ochag-2000-01-{index:02}.db")),
                b"old backup",
            )
            .unwrap();
        }
        let first = run_daily_maintenance(&store, &dir)
            .unwrap()
            .expect("today's backup");
        assert!(first.exists());
        let count = std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "db"))
            .count();
        assert_eq!(count, 14);
        assert!(run_daily_maintenance(&store, &dir).unwrap().is_none());
        let kinds = vec!["librarian.scan".to_owned()];
        let events = store
            .events(None, None, Some(&kinds), None, None, 10)
            .unwrap();
        assert_eq!(events.len(), 1);
        let backup = Store::open(&first).unwrap();
        assert_eq!(backup.stats().unwrap().total, 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
