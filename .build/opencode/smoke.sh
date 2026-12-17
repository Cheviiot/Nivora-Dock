#!/bin/sh
set -eu
test "$(id -u)" = 1000
sudo -n true
for tool in opencode cargo rustc node go bun pnpm uv clang gh chromium weston mcp-server-playwright; do
  command -v "$tool"
done
rustc --version
desktop-test sh -c 'xdotool getdisplaygeometry && scrot /tmp/test.png && test -s /tmp/test.png'
export OPENCODE_PASSWORD="$(cat /proc/sys/kernel/random/uuid)"
start.sh &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
curl -fsS --retry 20 --retry-connrefused --retry-delay 1 -u "opencode:$OPENCODE_PASSWORD" http://localhost:4096/api/info >/dev/null
test -s "$HOME/.config/opencode/AGENTS.md"
