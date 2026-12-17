#!/bin/sh
set -eu
test "$(id -u)" = 1000
sudo -n true
for tool in opencode cargo rustc node go bun pnpm uv clang gh chromium weston playwright-mcp; do
  command -v "$tool"
done
rustc --version
desktop-test sh -c 'xdotool getdisplaygeometry && scrot /tmp/test.png && test -s /tmp/test.png'
export SETUP_KEY="$(cat /proc/sys/kernel/random/uuid)"
password="$(cat /proc/sys/kernel/random/uuid)"
start.sh &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
base=http://127.0.0.1:4096
curl -fsS --retry 20 --retry-connrefused --retry-delay 1 "$base/" | grep -q 'Пароль сервера'
TEST_PASSWORD="$password" node /opt/nivora/browser.cjs
test "$(curl -s -o /dev/null -w '%{http_code}' "$base/api/info")" = 401
curl -fsS "$base/" | grep -qi '<html'
curl -fsS -u "opencode:$password" http://127.0.0.1:4097/api/info >/dev/null
grep -Fxq "Use the project conventions." "$HOME/.config/opencode/AGENTS.md"
test -s "$HOME/.local/state/opencode-setup/server.enc"
