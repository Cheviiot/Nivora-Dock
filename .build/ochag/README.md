# Очаг для Nivora Dock

Рецепт пакета `nivora-ochag` для umbrelOS. Исходники сервера — снимок
Rust-workspace Очага (`crates/ochag-*`, `Cargo.toml`, `Cargo.lock`,
`docs/ochag/memory-standard.md`) в `.build/ochag/src/` из ветки `rust-rewrite`
репозитория Sota (коммит `e476f3e`).

## Локальная проверка

Из корня репозитория:

```sh
python3 .build/ochag/test_package.py
podman build --format docker -t localhost/nivora-ochag:dev .build/ochag
```

Запуск образа с чистым томом и проверка чистого `ochag.db`, MCP, эмбеддингов,
суточной копии и сохранности после перезапуска:

```sh
data=$(mktemp -d); token=$(mktemp)
chown 1000:1000 "$data" 2>/dev/null || true
podman run -d --name ochag-smoke --cpus 2 --memory 3g \
  -p 127.0.0.1:14102:8080 -v "$data:/data" localhost/nivora-ochag:dev
# дождитесь /api/health, затем:
python3 .build/ochag/smoke.py --base http://127.0.0.1:14102 \
  --data-dir "$data" --token-file "$token"
podman rm -f ochag-smoke
podman run -d --name ochag-smoke --cpus 2 --memory 3g \
  -p 127.0.0.1:14102:8080 -v "$data:/data" localhost/nivora-ochag:dev
python3 .build/ochag/smoke.py --base http://127.0.0.1:14102 \
  --data-dir "$data" --token-file "$token"
podman rm -f ochag-smoke; rm -rf "$data" "$token"
```

## Сборка кандидата

Workflow `.github/workflows/ochag.yml` собирает образ под `linux/amd64` и
`linux/arm64`, проверяет чистую базу, MCP и перезапуск на обеих архитектурах,
затем собирает multi-platform digest и формирует кандидат
`stage/nivora-ochag`:

```sh
python3 .build/ochag/package.py sha256:<64 hex> stage
```

После проверки кандидата скопируйте `stage/nivora-ochag` в корень репозитория
как `nivora-ochag`, добавьте `icon.svg` и `README.md`, карточку в корневой
README и раздел в `docs/installation.md`. Образ в пакете закрепляется по
SHA-256; тег `rc-*` и артефакт `nivora-ochag-candidate` служат только для
подготовки релиза.

## Порты и данные

- `14101` — веб-центр через `app_proxy` Umbrel (`PROXY_AUTH_ADD: "true"`).
- `14102` — прямой порт MCP и REST для агентов (Bearer-токен Очага); не
  публикуйте его в интернет.
- `/data` — том приложения: `ochag.db`, `backups/`, при необходимости
  `forgejo.json` и `enroll.json`.

Первый токен удобно получить в веб-центре через форму выдачи на приватном
адресе; для уже настроенной базы можно отключить выдачу в `/data/enroll.json`
или выпустить токен командой
`podman exec nivora-ochag_server_1 ochag-admin token create <машина>`.
