const el = id => document.getElementById(id)
const settings = location.pathname === "/_settings"
const message = text => { el("message").textContent = text }
function showLogin() {
  el("panel").hidden = true
  el("login").hidden = false
  el("preferences").hidden = settings
  el("enter").textContent = settings ? "Войти в настройки" : "Войти"
}
async function post(path, body) {
  return fetch(path, {method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(body)})
}
el("login").onsubmit = async event => {
  event.preventDefault()
  el("enter").disabled = true
  try {
    const response = await post("/_login", {password: el("password").value})
    if (response.status === 204) location.reload()
    else message("Проверьте пароль сервера. После 10 ошибок подождите минуту.")
  } catch { message("Сервер недоступен.") }
  el("enter").disabled = false
}
let timer, expiry, version = 0
function clearCode() {
  clearInterval(expiry)
  el("code").hidden = true
  el("qr").removeAttribute("src")
  el("invite").value = ""
}
function displayCode(data) {
  clearCode()
  el("qr").src = "data:image/png;base64," + data.png
  el("invite").value = data.link
  el("code").hidden = false
  const end = Date.now() + data.seconds * 1000
  function tick() {
    const left = Math.ceil((end - Date.now()) / 1000)
    if (left <= 0) return clearCode()
    el("expiry").textContent = "Для одного клиента. Осталось " + left + " с. Не передавайте ссылку другим людям."
  }
  tick()
  expiry = setInterval(tick, 1000)
}
async function action(action) {
  clearTimeout(timer)
  const id = ++version
  try {
    const response = await post("/_settings", {action, name: el("node").value})
    if (id !== version) return
    if (response.status === 401) { clearCode(); showLogin(); return }
    if (!response.ok) throw new Error()
    if (action === "logout") { clearCode(); location.replace("/"); return }
    const data = await response.json()
    if (id !== version) return
    message("")
    el("panel").hidden = false
    el("login").hidden = true
    if (action === "pair") {
      displayCode(data)
    } else {
      const off = data.State === "off"
      const ready = data.State === "ready"
      const states = {
        off: "Tailscale выключен. Для подключения клиента на другом устройстве добавьте сервер в свою сеть.",
        ready: "Сервер подключён к Tailscale. Используйте адрес и пароль сервера или создайте одноразовую ссылку.",
        certificates: "Включите MagicDNS и HTTPS Certificates в настройках DNS сети Tailscale.",
        NeedsLogin: "Войдите в Tailscale, чтобы добавить устройство.",
        NeedsMachineAuth: "Подтвердите устройство в панели Tailscale.",
        error: "Не удалось подключиться. Отключите Tailscale и повторите попытку.",
      }
      el("status").textContent = states[data.State] || "Подключаем Tailscale…"
      el("enable").hidden = !off
      el("disable").hidden = off
      el("authorize").hidden = !/^https:\/\/login\.tailscale\.com\//.test(data.Login)
      if (!el("authorize").hidden) el("authorize").href = data.Login
      else el("authorize").removeAttribute("href")
      el("ready").hidden = !ready
      el("url").value = data.URL || ""
      if (!ready) clearCode()
      if (off) return
    }
    timer = setTimeout(() => action("status"), 3500)
  } catch {
    message("Не удалось выполнить действие. Проверьте подключение и обновите страницу.")
    el("panel").hidden = false
  }
}
el("enable").onsubmit = event => { event.preventDefault(); action("enable") }
el("signout").onclick = () => action("logout")
el("disable").onclick = () => action("disable")
el("pair").onclick = () => action("pair")
el("copy").onclick = async () => {
  el("invite").select()
  try { await navigator.clipboard.writeText(el("invite").value) }
  catch { document.execCommand("copy") }
}
if (settings) action("status")
else showLogin()
