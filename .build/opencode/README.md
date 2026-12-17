# OpenCode для Nivora Dock

Сборка для разработки. Сохраняет штатный интерфейс OpenCode. В репозитории магазина пакет появится после проверки образа на обеих архитектурах и установки в umbrelOS.

Из корня репозитория выполните:

```sh
docker build -t nivora-dev .build/opencode
docker run --rm --entrypoint sh nivora-dev /opt/nivora/smoke.sh
docker run --rm -it -p 127.0.0.1:4096:4096 -e OPENCODE_PASSWORD -v nivora-home:/home/opencode nivora-dev
```

Заранее задайте OPENCODE_PASSWORD в окружении. Вход на http://127.0.0.1:4096 под именем opencode. Не публикуйте порт в интернете. Агент получает sudo без пароля и может прочитать все доступные контейнеру данные. Используйте доверенные проекты. Не подключайте сокет Docker или домашний каталог хоста.

Проекты сохраняются в ~/Projects, конфигурация в ~/.config/opencode. Установки apt и изменения /opt исчезают при замене контейнера. Автовосстановления пока нет. Для X11 используйте desktop-test с командой приложения. Weston доступен отдельно.

Umbrel MCP отключён. Для ручной настройки добавьте объект из umbrel.example.json в mcp.servers глобальной конфигурации и передайте UMBREL_MCP_URL и UMBREL_MCP_TOKEN при запуске. Укажите адрес из настроек Umbrel, доступный из контейнера. Не сохраняйте токен в Git.
