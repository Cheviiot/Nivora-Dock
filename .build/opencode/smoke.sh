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
# Exercise the client's exact pairing handshake without publishing a listener.
TEST_PASSWORD="$password" node <<'JS'
const assert = require("node:assert/strict")
const base = "http://127.0.0.1:4097"
const auth = password => ({Authorization: "Basic " + Buffer.from("opencode:" + password).toString("base64")})
async function run() {
  assert.equal((await fetch(base+"/api/info")).status, 401)
  const reply = await fetch(base+"/api/pair", {method:"POST", headers:auth(process.env.TEST_PASSWORD)})
  assert.equal(reply.status, 200)
  const {code} = await reply.json()
  assert(code)
  const redeem = () => fetch(base+"/auth/connect/"+code, {headers:{Accept:"application/json"}})
  const grant = await redeem()
  assert.equal(grant.status, 200)
  const {token} = await grant.json()
  assert(token)
  assert.equal((await fetch(base+"/api/info", {headers: auth(token)})).status, 200)
  assert.equal((await redeem()).status, 401)
  console.log("Native OpenCode pairing and replay rejection passed")
}
run().catch(error => { console.error(error.message); process.exitCode = 1 })
JS
